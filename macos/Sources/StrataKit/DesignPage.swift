import AppKit
import WebKit

/// One design's browser, on a page an agent wrote, which is not trusted.
///
/// - It has the page's text from Strata, under an address of our own
///   (`strata-design://<random>/<name>`), and nothing else is at that
///   address. WebKit refuses a page from such an address every `file:` URL,
///   so it reads no local file, not even one beside it.
/// - Until remote loads are allowed, a content security policy and a rule
///   list keep it off the network together. The policy comes with the page,
///   which cannot take it back; the rules are asked about every load, also of
///   a frame without the policy. Neither is enough alone: a `preconnect` gets
///   past the policy and WebTransport past the rules. WebRTC gets past both,
///   so it is turned off, and a page is not shown where it can't be. What
///   needs only one of them is turned off too, where WebKit has a switch.
/// - It keeps nothing. Each has a data store of its own, in memory. Allowing
///   remote loads takes another `DesignPage`, which starts empty.
/// - It stays on its page: no other address in the window, no windows, no
///   downloads, no permissions, no file picker.
///
/// Scripts of ours run in `world`, where the page's cannot reach them. So
/// does the annotator, the only one that can call the app.
final class DesignPage: NSObject {
    enum Outcome: Equatable {
        case shown
        case failed(String)
        /// It was given another page meanwhile.
        case replaced
    }

    static let scheme = "strata-design"
    static let world = WKContentWorld.world(name: "strata")
    /// How long a page may take to begin to show. One that is busy with
    /// itself never does.
    static var patience = Duration.seconds(5)

    let view: WKWebView
    let isRemote: Bool
    let background: NSColor
    private let address: URL
    private let source: Source
    private var navigation: WKNavigation?
    private var onOutcome: ((Outcome) -> Void)?
    /// Where to scroll to once the page is there.
    private var place: CGPoint?
    /// Its process ended by itself.
    var onCrash: () -> Void = {}
    /// The user marked it up. Not before a page is there.
    var onMark: (Marked) -> Void = { _ in }
    /// What is drawn on it.
    var marks = Marks() {
        didSet { if marks != oldValue { mark() } }
    }
    /// Notes can be made on it.
    let isAnnotated: Bool

    /// `rules` are `Self.rules()`, or `nil` to allow remote loads.
    init(rules: WKContentRuleList?, theme: Theme, name: String) {
        isRemote = rules == nil
        var address = URLComponents()
        address.scheme = Self.scheme
        address.host = UUID().uuidString.lowercased()
        address.path = "/" + name
        self.address = address.url ?? URL(string: Self.scheme + "://design/")!
        source = Source(address: self.address, policy: rules == nil ? nil : Self.policy)

        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .nonPersistent()
        configuration.setURLSchemeHandler(source, forURLScheme: Self.scheme)
        configuration.mediaTypesRequiringUserActionForPlayback = .all
        configuration.allowsAirPlayForMediaPlayback = false
        // Keeps the last revision on screen until the next one is there.
        configuration.suppressesIncrementalRendering = rules != nil
        let preferences = configuration.preferences
        preferences.javaScriptCanOpenWindowsAutomatically = false
        preferences.isElementFullscreenEnabled = false
        if let rules {
            configuration.userContentController.add(rules)
            for (setter, key) in Self.switches where preferences.responds(to: Selector((setter))) {
                preferences.setValue(false, forKey: key)
            }
            Self.turnOffFeatures(of: preferences)
        }
        configuration.userContentController.addUserScript(
            WKUserScript(
                source: Self.script(for: theme), injectionTime: .atDocumentStart, forMainFrameOnly: true,
                in: Self.world))
        let annotator = Annotator.script()
        isAnnotated = annotator != nil
        let handler = Annotator.Handler()
        if let annotator {
            configuration.userContentController.add(handler, contentWorld: Self.world, name: "strata")
            configuration.userContentController.addUserScript(
                WKUserScript(
                    source: annotator, injectionTime: .atDocumentStart, forMainFrameOnly: true, in: Self.world))
        }
        background = NSColor(hex: theme.background)
        view = PageView(frame: .zero, configuration: configuration)
        super.init()
        handler.page = self
        (view as? PageView)?.page = self
        view.navigationDelegate = self
        view.uiDelegate = self
        // It would load the link's page, outside of all this.
        view.allowsLinkPreview = false
        view.underPageBackgroundColor = background
        // Or a page is white before it is drawn.
        if view.responds(to: Selector(("_setDrawsBackground:"))) {
            view.setValue(false, forKey: "drawsBackground")
        }
    }

    /// What the policy and the rules let through: setters and keys. They have
    /// no public switch. The tests take one away.
    static var switches = [
        ("_setPeerConnectionEnabled:", "peerConnectionEnabled"),
        ("_setDNSPrefetchingEnabled:", "DNSPrefetchingEnabled"),
    ]

    /// Why a page can't be kept off the network here, if it can't.
    static var cannotConfine: String? {
        switches.first { !WKPreferences.instancesRespond(to: Selector(($0.0))) }
            .map { "WebKit has no switch for \($0.1) any more" }
    }

    /// Those that the policy or the rules stop as well.
    private static func turnOffFeatures(of preferences: WKPreferences) {
        let list = Selector(("_features")), set = Selector(("_setEnabled:forFeature:"))
        guard WKPreferences.responds(to: list), let method = preferences.method(for: set),
            preferences.responds(to: set),
            let features = WKPreferences.perform(list)?.takeUnretainedValue() as? [NSObject]
        else { return }
        typealias Setter = @convention(c) (NSObject, Selector, Bool, NSObject) -> Void
        let turn = unsafeBitCast(method, to: Setter.self)
        for feature in features where feature.responds(to: Selector(("key"))) {
            guard let key = feature.value(forKey: "key") as? String,
                ["WebTransportEnabled", "LinkPreconnect"].contains(key)
            else { continue }
            turn(preferences, set, false, feature)
        }
    }

    /// What the page may use until remote loads are allowed: itself.
    private static let policy: String = {
        let inline = "data: blob:"
        return [
            "default-src 'none'",
            "script-src 'unsafe-inline' 'unsafe-eval' \(inline)",
            "style-src 'unsafe-inline' \(inline)",
            "img-src \(inline)", "font-src \(inline)", "media-src \(inline)", "connect-src \(inline)",
            "frame-src \(inline)", "worker-src \(inline)",
            "form-action 'none'", "base-uri 'none'",
        ].joined(separator: "; ")
    }()

    private static var compiled: Task<WKContentRuleList, any Error>?

    /// Block every load but of what is in the page. Without them no page is
    /// shown.
    static func rules() async throws -> WKContentRuleList {
        if let compiled, let rules = try? await compiled.value { return rules }
        let task = Task {
            let directory = FileManager.default.temporaryDirectory
                .appending(path: "strata-design-rules-\(getpid())")
            defer { try? FileManager.default.removeItem(at: directory) }
            try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
            var rules = [#"{"trigger":{"url-filter":".*"},"action":{"type":"block"}}"#]
            rules += [scheme, "data", "blob", "about"].map {
                #"{"trigger":{"url-filter":"^\#($0):"},"action":{"type":"ignore-previous-rules"}}"#
            }
            guard let store = WKContentRuleListStore(url: directory),
                let list = try await store.compileContentRuleList(
                    forIdentifier: "design", encodedContentRuleList: "[\(rules.joined(separator: ","))]")
            else { throw CallError(message: "WebKit has no content rules") }
            return list
        }
        compiled = task
        return try await task.value
    }

    // MARK: Showing a page

    /// Shows `page`, scrolled to `place`. It is shown once its text is
    /// there, and what belongs to it, unless that takes long.
    /// What it says is of `design` from then on.
    func show(_ page: Data, at place: CGPoint? = nil, of design: Int? = nil) async -> Outcome {
        finish(.replaced)
        self.place = place
        source.page = page
        hasBegun = false
        next = design
        return await withCheckedContinuation { continuation in
            onOutcome = { continuation.resume(returning: $0) }
            navigation = view.load(URLRequest(url: address))
            wait(for: navigation)
        }
    }

    private var hasBegun = false
    private var next: Int?
    /// The design that is in the view, also while another one loads.
    private(set) var design: Int?

    private func wait(for navigation: WKNavigation?) {
        Task { [weak self] in
            while true {
                try? await Task.sleep(for: Self.patience)
                guard let self, self.navigation === navigation, self.onOutcome != nil else { return }
                let state: String? = self.hasBegun ? await self.run("document.readyState") : nil
                guard self.navigation === navigation, self.onOutcome != nil else { return }
                guard let state else { return self.finish(.failed("it does not answer.")) }
                if state != "loading" { return await self.settle(navigation) }
            }
        }
    }

    private func settle(_ navigation: WKNavigation?) async {
        guard navigation === self.navigation else { return }
        if let place, place != .zero {
            let _: Bool? = await run("scrollTo({left: \(place.x), top: \(place.y), behavior: 'instant'}), true")
        }
        guard navigation === self.navigation else { return }
        place = nil
        finish(.shown)
    }

    private func finish(_ outcome: Outcome) {
        let tell = onOutcome
        onOutcome = nil
        tell?(outcome)
    }

    /// Where it is scrolled to, if it answers.
    func scrolled() async -> CGPoint? {
        let place: [Double]? = await run("[scrollX, scrollY]")
        return place.flatMap { $0.count == 2 ? CGPoint(x: $0[0], y: $0[1]) : nil }
    }

    /// What a script of ours returns, or `nil` if it fails or takes long: a
    /// page can be busy for good.
    func run<Value: Sendable>(_ script: String) async -> Value? {
        await withCheckedContinuation { continuation in
            var isOver = false
            func end(_ value: Value?) {
                guard !isOver else { return }
                isOver = true
                continuation.resume(returning: value)
            }
            view.evaluateJavaScript(script, in: nil, in: Self.world) { end((try? $0.get()) as? Value) }
            Task {
                try? await Task.sleep(for: .milliseconds(500))
                end(nil)
            }
        }
    }

    // MARK: Marks

    func receive(_ marked: Marked) {
        switch marked {
        case .ready: mark()
        // The page that is about to go would say where its notes were.
        case .placed where !hasBegun: break
        default: onMark(marked)
        }
    }

    private func mark() {
        guard isAnnotated, source.page != nil, let json = try? JSONEncoder().encode(marks) else { return }
        view.evaluateJavaScript(
            "globalThis.strataSet?.(\(String(decoding: json, as: UTF8.self)))", in: nil, in: Self.world)
    }

    /// Has it tell of an answer that is still being typed.
    func flush() async { let _: Bool? = await run("globalThis.strataFlush?.(), true") }

    // MARK: The theme

    /// The names are the agent's guidance's (sidecar/strata_sidecar/design.py)
    /// and the sizes nix/theme.nix's. The fonts are Strata's own here.
    static func variables(of theme: Theme) -> [String: String] {
        [
            "--strata-background": "#" + theme.background,
            "--strata-surface": "#" + theme.surface,
            "--strata-surface-high": "#" + theme.surfaceHigh,
            "--strata-text": "#" + theme.foreground,
            "--strata-text-2": "#" + theme.text2,
            "--strata-text-3": "#" + theme.text3,
            "--strata-border": "#" + theme.muted,
            "--strata-accent": "#" + theme.accent,
            "--strata-ok": "#" + theme.ok,
            "--strata-warning": "#" + theme.warn,
            "--strata-error": "#" + theme.error,
            "--strata-font-sans": "system-ui, sans-serif",
            "--strata-font-mono": "ui-monospace, monospace",
            "--strata-font-size": "14px",
            "--strata-radius-chip": "4px",
            "--strata-radius-row": "8px",
            "--strata-radius-card": "12px",
            "--strata-radius-panel": "16px",
        ]
    }

    /// Puts them on `:root` before the page's own styles, as values and not
    /// as text of a style sheet.
    private static func script(for theme: Theme) -> String {
        let json = (try? JSONEncoder().encode(variables(of: theme))) ?? Data("{}".utf8)
        return """
            (() => {
                const vars = \(String(decoding: json, as: UTF8.self));
                const sheet = new CSSStyleSheet();
                sheet.insertRule(":root {}");
                for (const name of Object.keys(vars)) sheet.cssRules[0].style.setProperty(name, vars[name]);
                document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
            })();
            """
    }

    /// Its menu has only what stays in the page: WebKit's own downloads a
    /// link past the policy, the rules and the delegates.
    private final class PageView: WKWebView {
        weak var page: DesignPage?

        /// The click that comes from another window pins a note too.
        override func acceptsFirstMouse(for event: NSEvent?) -> Bool {
            page?.marks.exploring == false || super.acceptsFirstMouse(for: event)
        }

        override func willOpenMenu(_ menu: NSMenu, with event: NSEvent) {
            super.willOpenMenu(menu, with: event)
            DesignPage.trim(menu)
        }
    }

    static func trim(_ menu: NSMenu) {
        let keep = ["Copy", "CopyLink", "LookUp"].map { "WKMenuItemIdentifier" + $0 }
        for item in menu.items where !keep.contains(item.identifier?.rawValue ?? "") { menu.removeItem(item) }
    }

    /// Gives WebKit the page, and nothing at any other address.
    private final class Source: NSObject, WKURLSchemeHandler {
        let address: URL
        let policy: String?
        var page: Data?

        init(address: URL, policy: String?) {
            self.address = address
            self.policy = policy
        }

        func webView(_ view: WKWebView, start task: any WKURLSchemeTask) {
            guard let page, let url = task.request.url, DesignPage.isSame(url, address) else {
                return task.didFailWithError(URLError(.fileDoesNotExist))
            }
            var headers = ["Content-Type": "text/html; charset=utf-8", "Cache-Control": "no-store"]
            headers["Content-Security-Policy"] = policy
            guard
                let response = HTTPURLResponse(
                    url: url, statusCode: 200, httpVersion: nil, headerFields: headers)
            else { return task.didFailWithError(URLError(.badServerResponse)) }
            task.didReceive(response)
            task.didReceive(page)
            task.didFinish()
        }

        func webView(_ view: WKWebView, stop task: any WKURLSchemeTask) {}
    }

    /// Whatever comes after the path.
    private static func isSame(_ one: URL, _ other: URL) -> Bool {
        one.scheme == other.scheme && one.host() == other.host() && one.path() == other.path()
    }

    /// Whether a frame may show `url`: only the design in the window itself.
    func allows(_ url: URL, inMainFrame: Bool) -> Bool {
        if inMainFrame { return Self.isSame(url, address) }
        switch url.scheme {
        case "about", "data", "blob": return true
        case "http", "https": return isRemote
        default: return false
        }
    }
}

extension DesignPage: WKNavigationDelegate {
    func webView(
        _ view: WKWebView, decidePolicyFor action: WKNavigationAction
    ) async -> WKNavigationActionPolicy {
        guard let url = action.request.url, let frame = action.targetFrame, !action.shouldPerformDownload
        else { return .cancel }
        return allows(url, inMainFrame: frame.isMainFrame) ? .allow : .cancel
    }

    /// Never a download.
    func webView(
        _ view: WKWebView, decidePolicyFor response: WKNavigationResponse
    ) async -> WKNavigationResponsePolicy {
        response.canShowMIMEType ? .allow : .cancel
    }

    func webView(_ view: WKWebView, didCommit navigation: WKNavigation?) {
        if navigation === self.navigation { (hasBegun, design) = (true, next) }
    }

    func webView(_ view: WKWebView, didFinish navigation: WKNavigation?) {
        Task { await settle(navigation) }
    }

    func webView(_ view: WKWebView, didFail navigation: WKNavigation?, withError error: any Error) {
        if navigation === self.navigation { finish(.failed(error.localizedDescription)) }
    }

    func webView(
        _ view: WKWebView, didFailProvisionalNavigation navigation: WKNavigation?, withError error: any Error
    ) {
        if navigation === self.navigation { finish(.failed(error.localizedDescription)) }
    }

    func webViewWebContentProcessDidTerminate(_ view: WKWebView) {
        finish(.failed("its process stopped."))
        onCrash()
    }
}

extension DesignPage: WKUIDelegate {
    /// No windows.
    func webView(
        _ view: WKWebView, createWebViewWith configuration: WKWebViewConfiguration,
        for action: WKNavigationAction, windowFeatures: WKWindowFeatures
    ) -> WKWebView? { nil }

    /// Without this, macOS would ask the user.
    func webView(
        _ view: WKWebView, decideMediaCapturePermissionsFor origin: WKSecurityOrigin,
        initiatedBy frame: WKFrameInfo, type: WKMediaCaptureType
    ) async -> WKPermissionDecision { .deny }

    // The others that are not here do nothing: a page's alerts, and choosing
    // a file for it.
}
