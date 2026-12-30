import AppKit
import Foundation
import Network
import Testing
import WebKit

@testable import StrataKit

/// WebKit starts processes of its own, which a sandboxed build may not let
/// it. Only a build of Nix's may do without: elsewhere the tests fail then.
enum WebKitProbe {
    private static let probe = Task { @MainActor in
        guard NSUserName().hasPrefix("_nixbld") else { return true }
        let view = WKWebView()
        view.loadHTMLString("x", baseURL: nil)
        for _ in 0..<100 {
            try? await Task.sleep(for: .milliseconds(100))
            if !view.isLoading { return view.url != nil }
        }
        return false
    }

    static func runs() async -> Bool { await probe.value }
}

/// A worktree with a design in it, in a directory with a secret beside it,
/// as nix/tests/design-page.nix makes them.
final class Tree {
    static let pages = URL(filePath: #filePath).deletingLastPathComponent()
        .appending(path: "../../../nix/tests/design-page").standardized

    let root = FileManager.default.temporaryDirectory.appending(path: "strata-design-test-\(UUID().uuidString)")
    var worktree: String { root.appending(path: "wt").path }
    var designs: URL { root.appending(path: "wt/.strata/design") }

    init() throws {
        Annotator.file = Self.pages.appending(path: "../../../shell/design/annotator.js").standardized
        try FileManager.default.createDirectory(at: designs, withIntermediateDirectories: true)
        try Data("the secret".utf8).write(to: root.appending(path: "secret.txt"))
        for page in try FileManager.default.contentsOfDirectory(at: Self.pages, includingPropertiesForKeys: nil) {
            try FileManager.default.copyItem(at: page, to: designs.appending(path: page.lastPathComponent))
        }
    }

    deinit { try? FileManager.default.removeItem(at: root) }

    func path(_ name: String) -> String { designs.appending(path: name).path }

    func write(_ name: String, _ text: String) throws {
        try Data(text.utf8).write(to: designs.appending(path: name), options: .atomic)
    }

    func read(_ name: String) throws -> Data { try DesignFile.read(path(name), in: worktree) }
}

/// Everything that reaches this Mac on a port: what a page loaded.
final class Listener {
    private(set) var heard: Set<String> = []
    private let tcp: NWListener
    private let udp: NWListener
    var port: UInt16 { tcp.port?.rawValue ?? 0 }
    var udpPort: UInt16 { udp.port?.rawValue ?? 0 }

    init() async throws {
        let local = NWParameters.tcp
        local.requiredInterfaceType = .loopback
        tcp = try NWListener(using: local)
        let datagrams = NWParameters.udp
        datagrams.requiredInterfaceType = .loopback
        udp = try NWListener(using: datagrams)
        for (listener, name) in [(tcp, "tcp"), (udp, "udp")] {
            listener.newConnectionHandler = { [weak self] connection in
                MainActor.assumeIsolated {
                    self?.heard.insert(name)
                    connection.start(queue: .main)
                    connection.receive(minimumIncompleteLength: 1, maximumLength: 4096) { data, _, _, _ in
                        MainActor.assumeIsolated {
                            let line = String(decoding: data ?? Data(), as: UTF8.self)
                                .split(separator: "\r\n").first ?? ""
                            let words = line.split(separator: " ")
                            if name == "tcp", words.count > 1 { self?.heard.insert(String(words[1])) }
                            let reply = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 2\r\nAccess-Control-Allow-Origin: *\r\n\r\nok"
                            connection.send(
                                content: name == "tcp" ? Data(reply.utf8) : nil,
                                completion: .contentProcessed { _ in connection.cancel() })
                        }
                    }
                }
            }
            listener.start(queue: .main)
        }
        for _ in 0..<100 where port == 0 || udpPort == 0 { try await Task.sleep(for: .milliseconds(10)) }
    }

    func stop() {
        tcp.cancel()
        udp.cancel()
    }
}

/// What a script in the page's own world returns.
private func page<Value: Sendable>(_ page: DesignPage, _ script: String) async -> Value? {
    await withCheckedContinuation { continuation in
        page.view.evaluateJavaScript(script, in: nil, in: .page) {
            continuation.resume(returning: (try? $0.get()) as? Value)
        }
    }
}

/// The page's `results`, once it is done.
private func results(_ design: DesignPage) async throws -> [String: JSON] {
    for _ in 0..<100 {
        let text: String? = await page(design, "window.results?.done ? JSON.stringify(results) : null")
        if let text { return try JSONDecoder().decode([String: JSON].self, from: Data(text.utf8)) }
        try await Task.sleep(for: .milliseconds(50))
    }
    throw CallError(message: "the page is not done")
}

@Suite struct DesignFileTests {
    private let tree: Tree
    private let refusal = DesignFile.Refusal(why: "it is not an .html file inside the worktree (any more).")

    init() throws { tree = try Tree() }

    private func link(_ name: String, to target: String) throws {
        try FileManager.default.createSymbolicLink(atPath: tree.path(name), withDestinationPath: target)
    }

    @Test func aPageInTheWorktreeIsRead() throws {
        #expect(try tree.read("theme.html").count > 100)
        // A link that stays inside is as good.
        try link("inside.html", to: "theme.html")
        #expect(try tree.read("inside.html") == tree.read("theme.html"))
        try tree.write("upper.HTML", "x")
        #expect(try tree.read("upper.HTML") == Data("x".utf8))
    }

    @Test func nothingElseIs() throws {
        let outside = tree.root.appending(path: "outside.html").path
        try Data("secret".utf8).write(to: URL(filePath: outside))
        // Its name begins as the worktree's does.
        let beside = tree.root.appending(path: "wt2")
        try FileManager.default.createDirectory(at: beside, withIntermediateDirectories: true)
        try Data("secret".utf8).write(to: beside.appending(path: "x.html"))

        try link("out.html", to: outside)
        try link("text.html", to: "app.js")
        try link("away.html", to: beside.appending(path: "x.html").path)
        try FileManager.default.createDirectory(atPath: tree.path("dir.html"), withIntermediateDirectories: true)
        #expect(mkfifo(tree.path("pipe.html"), 0o600) == 0)
        for name in [
            "out.html", "text.html", "away.html", "dir.html", "pipe.html", "app.js", "gone.html",
            "../../../outside.html",
        ] {
            #expect(throws: refusal, "\(name)") { try tree.read(name) }
        }
        #expect(throws: refusal) { try DesignFile.read(outside, in: tree.worktree) }
        // Nor through a directory that is a link.
        try link("dir", to: beside.path)
        #expect(throws: refusal) { try tree.read("dir/x.html") }
    }

    @Test func aBigOneIsNot() throws {
        let file = tree.path("big.html")
        FileManager.default.createFile(atPath: file, contents: nil)
        #expect(truncate(file, off_t(DesignFile.most) + 1) == 0)
        #expect(throws: DesignFile.Refusal(why: "it is too big.")) { try tree.read("big.html") }
    }
}

/// One after another: they change what all pages share, and one that waits for
/// others is late.
@Suite(.serialized, .enabled("WebKit does not run in this build") { await WebKitProbe.runs() }) enum WebKitTests {}

extension WebKitTests {
/// What a page an agent wrote can reach, in a real WebKit.
@Suite struct DesignPageTests {
    private let tree: Tree
    /// WebKit throttles a page that is on no screen.
    private let window = NSWindow(
        contentRect: NSRect(x: -4000, y: 0, width: 800, height: 600), styleMask: [.borderless],
        backing: .buffered, defer: false)

    init() throws {
        tree = try Tree()
        window.isReleasedWhenClosed = false
    }

    private func open(_ text: Data, remote: Bool = false) async throws -> DesignPage {
        let design = DesignPage(
            rules: remote ? nil : try await DesignPage.rules(), theme: Theme(), name: "design.html")
        design.view.frame = NSRect(x: 0, y: 0, width: 800, height: 600)
        window.contentView = design.view
        #expect(await design.show(text) == .shown)
        return design
    }

    private func open(_ name: String, remote: Bool = false) async throws -> DesignPage {
        try await open(try tree.read(name), remote: remote)
    }

    private func open(html: String, remote: Bool = false) async throws -> DesignPage {
        try await open(Data(html.utf8), remote: remote)
    }

    @Test(arguments: [false, true]) func noLocalFileIsRead(remote: Bool) async throws {
        let design = try await open("probe.html", remote: remote)
        let read = try await results(design)
        #expect(read["fetch"] == .string("error"))
        #expect(read["xhr"] == .string("error"))
        #expect(read["frame"] == .string("") || read["frame"] == .string("error"))
        #expect(read["siblingScript"] == .bool(false))
        #expect(read["siblingStyle"] == .bool(false))
        #expect(read["siblingImage"]?.pretty == "0")
        #expect(read["inlineImage"]?.pretty == "7")

        // By its full address too, in every way there is.
        let secret = tree.root.appending(path: "secret.txt").absoluteString
        let other = try await open(
            html: """
                <iframe id=f src="\(secret)"></iframe><object id=o data="\(secret)"></object>
                <embed src="\(secret)"><img id=i src="file://\(tree.path("pic.svg"))">
                <link rel=stylesheet href="file://\(tree.path("style.css"))">
                <script src="file://\(tree.path("app.js"))"></script>
                <script>
                window.results = {};
                fetch("\(secret)").then(r => r.text()).then(t => results.fetch = t, () => results.fetch = "error");
                try { new Worker("file://\(tree.path("app.js"))"); } catch { results.worker = "error"; }
                setTimeout(() => {
                    try { results.frame = f.contentDocument.body.textContent; } catch { results.frame = ""; }
                    try { results.object = o.contentDocument.body.textContent; } catch { results.object = ""; }
                    results.image = i.naturalWidth;
                    results.script = window.siblingScript === true;
                    results.margin = getComputedStyle(document.body).marginLeft;
                    results.done = true;
                }, 500);
                </script>
                """, remote: remote)
        let tried = try await results(other)
        #expect(tried["fetch"] == .string("error"))
        #expect(tried["frame"] == .string(""))
        #expect(tried["object"] == .string(""))
        #expect(tried["image"]?.pretty == "0")
        #expect(tried["script"] == .bool(false))
        #expect(tried["margin"] != .string("77px"))
    }

    /// A page that loads in every way there is.
    private func loads(_ listener: Listener) -> String {
        let at = "127.0.0.1:\(listener.port)"
        let web = "http://\(at)"
        let nested = "<img src='\(web)/nested'><script>fetch('\(web)/nested-fetch')</script>"
        return """
            <html><head>
            <link rel=preconnect href="\(web)"><link rel=dns-prefetch href="\(web)">
            <link rel=preload as=image href="\(web)/preload"><link rel=prefetch href="\(web)/prefetch">
            <link rel=stylesheet href="\(web)/link.css"><link rel=icon href="\(web)/icon">
            <link rel=modulepreload href="\(web)/module.js"><link rel=manifest href="\(web)/manifest">
            <style>
            @import url("\(web)/import.css");
            @font-face { font-family: x; src: url("\(web)/font"); }
            body { background: url("\(web)/background"); font-family: x; }
            </style>
            <script src="\(web)/script.js"></script>
            </head><body>text
            <img src="\(web)/image"><img srcset="\(web)/srcset 1x">
            <picture><source srcset="\(web)/source"><img></picture>
            <video src="\(web)/video" poster="\(web)/poster" preload=auto autoplay muted></video>
            <audio src="\(web)/audio" preload=auto></audio>
            <iframe src="\(web)/frame"></iframe><iframe srcdoc="\(nested)"></iframe>
            <iframe src="data:text/html,\(nested.addingPercentEncoding(withAllowedCharacters: .alphanumerics) ?? "")"></iframe>
            <object data="\(web)/object"></object><embed src="\(web)/embed">
            <svg><image href="\(web)/svg-image" /><use href="\(web)/svg-use#a" /></svg>
            <form id=form action="\(web)/form" method=post target=hole></form><iframe name=hole></iframe>
            <a id=ping href="#x" ping="\(web)/ping">x</a>
            <script>
            const quiet = work => { try { const r = work(); if (r?.catch) r.catch(() => {}); } catch {} };
            quiet(() => fetch("\(web)/fetch"));
            quiet(() => fetch("\(web)/no-cors", { mode: "no-cors", keepalive: true }));
            quiet(() => { const x = new XMLHttpRequest(); x.open("GET", "\(web)/xhr"); x.send(); });
            quiet(() => navigator.sendBeacon("\(web)/beacon", "x"));
            quiet(() => new EventSource("\(web)/events"));
            quiet(() => new WebSocket("ws://\(at)/socket"));
            quiet(() => new WebTransport("https://127.0.0.1:\(listener.udpPort)/transport").ready);
            quiet(() => import("\(web)/import.js"));
            quiet(() => new Worker(URL.createObjectURL(new Blob(["fetch('\(web)/worker')"]))));
            quiet(() => navigator.serviceWorker?.register("\(web)/service.js"));
            quiet(() => form.submit());
            quiet(() => ping.click());
            quiet(() => {
                const peer = new RTCPeerConnection({ iceServers: [
                    { urls: "stun:127.0.0.1:\(listener.udpPort)" },
                    { urls: "turn:127.0.0.1:\(listener.port)?transport=tcp", username: "a", credential: "b" },
                ] });
                peer.createDataChannel("x");
                return peer.createOffer().then(offer => peer.setLocalDescription(offer));
            });
            </script></body></html>
            """
    }

    @Test func nothingIsLoadedUntilItIsAllowed() async throws {
        let listener = try await Listener()
        defer { listener.stop() }
        let text = Data(loads(listener).utf8)
        let design = try await open(text)
        try await Task.sleep(for: .seconds(2))
        #expect(listener.heard == [])
        // Not by what it adds later, nor with its policy taken away.
        let _: Bool? = await page(
            design,
            """
            document.querySelectorAll("meta").forEach(m => m.remove());
            const later = new Image(); later.src = "http://127.0.0.1:\(listener.port)/later";
            const frame = document.createElement("iframe");
            document.body.append(frame);
            frame.contentWindow.fetch("http://127.0.0.1:\(listener.port)/frame-fetch").catch(() => {});
            document.cookie = "a=b";
            true
            """)
        try await Task.sleep(for: .milliseconds(500))
        #expect(listener.heard == [])
        let rtc: String? = await page(design, "typeof RTCPeerConnection")
        #expect(rtc == "undefined")
        let transport: String? = await page(design, "typeof WebTransport")
        #expect(transport == "undefined")

        // The same page gets them once they are allowed, so they were asked for.
        _ = try await open(text, remote: true)
        let some: Set = [
            "tcp", "/image", "/script.js", "/fetch", "/link.css", "/import.css", "/frame", "/nested",
            "/socket", "/xhr", "/font", "/worker", "/beacon", "/form",
        ]
        for _ in 0..<200 where !some.isSubset(of: listener.heard) {
            try await Task.sleep(for: .milliseconds(50))
        }
        #expect(some.subtracting(listener.heard) == [])
    }

    @Test(arguments: [false, true]) func itStaysOnItsPage(remote: Bool) async throws {
        let listener = try await Listener()
        defer { listener.stop() }
        let web = "http://127.0.0.1:\(listener.port)"
        let design = try await open(
            html: """
                <a id=link href="\(web)/link">x</a><a id=blank target=_blank href="\(web)/blank">x</a>
                <a id=save download=x href="data:text/plain,x">x</a>
                <form id=form action="\(web)/form"></form><script>window.mine = true</script>
                """, remote: remote)
        let address = design.view.url
        // Other tests open and close windows of ours meanwhile.
        func windows() -> Int { NSApplication.shared.windows.count { type(of: $0) == NSWindow.self } }
        let before = windows()
        for leave in [
            "location = '\(web)/location'", "location.replace('file:///etc/hosts')", "link.click()",
            "blank.click()", "form.submit()", "save.click()", "location = 'data:text/html,x'",
            "location = 'strata-design://other/x.html'", "location = 'strata-design:' + '//' + location.host + '/y.html'",
            "window.open('\(web)/open')", "location = 'javascript:document.write(1)'", "location = 'about:blank'",
            "document.head.innerHTML = '<meta http-equiv=refresh content=\"0;url=\(web)/refresh\">'",
            "document.body.append(Object.assign(document.createElement('iframe'), "
                + "{srcdoc: '<script>top.location = \"\(web)/top\"</' + 'script>'}))",
            "location = 'mailto:a@example.com'", "location = 'x-apple.systempreferences:'",
        ] {
            let _: Bool? = await page(design, leave + "; true")
            try await Task.sleep(for: .milliseconds(100))
            #expect(design.view.url == address, "\(leave)")
        }
        #expect(listener.heard.filter { $0.hasPrefix("/") } == [])
        #expect(windows() == before)
        let opened: Bool? = await page(design, "window.open('\(web)/open') === null")
        #expect(opened == true)
        // A place in the page is no other page.
        let hash: String? = await page(design, "location.hash = '#there'; location.hash")
        #expect(hash == "#there")
    }

    @Test func itsMenuLoadsNothing() async throws {
        let menu = NSMenu()
        for name in [
            "OpenLink", "OpenLinkInNewWindow", "DownloadLinkedFile", "CopyLink", "DownloadImage",
            "OpenImageInNewWindow", "OpenFrameInNewWindow", "SearchWeb", "Copy", "LookUp", "Reload",
        ] {
            let item = NSMenuItem(title: name, action: nil, keyEquivalent: "")
            item.identifier = .init("WKMenuItemIdentifier" + name)
            menu.addItem(item)
        }
        menu.addItem(.separator())
        menu.addItem(NSMenuItem(title: "new in some WebKit", action: nil, keyEquivalent: ""))
        let design = try await open(html: "x")
        let event = try #require(
            NSEvent.mouseEvent(
                with: .rightMouseDown, location: .zero, modifierFlags: [], timestamp: 0,
                windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
        design.view.willOpenMenu(menu, with: event)
        #expect(menu.items.map(\.title) == ["CopyLink", "Copy", "LookUp"])
    }

    @Test func framesHaveOnlyWhatIsInThePage() async throws {
        let design = try await open(html: "x")
        let remote = try await open(html: "x", remote: true)
        for (address, off, on) in [
            ("about:srcdoc", true, true), ("data:text/html,x", true, true), ("blob:null/1", true, true),
            ("http://a.b/", false, true), ("https://a.b/", false, true), ("file:///etc/hosts", false, false),
            ("strata-design://x/y.html", false, false), ("mailto:x", false, false),
        ] {
            let url = try #require(URL(string: address))
            #expect(design.allows(url, inMainFrame: false) == off, "\(address)")
            #expect(remote.allows(url, inMainFrame: false) == on, "\(address)")
            #expect(!design.allows(url, inMainFrame: true) && !remote.allows(url, inMainFrame: true), "\(address)")
        }
    }

    @Test func itMayDoNothingToTheMac() async throws {
        let design = try await open(
            html: """
                <script>
                window.results = {};
                const say = (key, work) => work().then(() => results[key] = "yes", () => results[key] = "no");
                const all = [
                    say("camera", async () => navigator.mediaDevices.getUserMedia({ video: true, audio: true })),
                    say("screen", async () => navigator.mediaDevices.getDisplayMedia()),
                    say("place", () => new Promise((y, n) => navigator.geolocation.getCurrentPosition(y, n))),
                ];
                setTimeout(() => results.done = true, 1500);
                </script>
                """)
        let read = try await results(design)
        #expect(read["camera"] == .string("no") && read["screen"] == .string("no"), "\(read)")
        // Never answered is as good.
        #expect(read["place"] != .string("yes"))
    }

    @Test func nothingIsKeptOrShared() async throws {
        let first = try await open("store.html")
        let second = try await open("store.html")
        let allowed = try await open("store.html", remote: true)
        var stored: Set<String> = []
        for design in [first, second, allowed] {
            let read = try await results(design)
            #expect(read["stored"] == .null)
            #expect(read["heard"] == .array([]))
            #expect(!design.view.configuration.websiteDataStore.isPersistent)
            if case .string(let mine) = read["mine"] { stored.insert(mine) }
        }
        #expect(stored.count == 3)
    }

    @Test func itHasTheThemesColours() async throws {
        let read = try await results(try await open("theme.html"))
        #expect(read["background"] == .string("rgb(30, 30, 46)"))
        #expect(read["text"] == .string("rgb(205, 214, 244)"))
        #expect(read["surface"] == .string("rgb(24, 24, 37)"))
        #expect(read["family"] == .string("system-ui, sans-serif"))
        #expect(read["size"] == .string("14px"))
        #expect(read["radius"] == .string("12px"))
        #expect(read["mock"] == .string("rgb(17, 34, 51)"))
        #expect(read["unknown"] == .string("rgb(1, 2, 3)"))
        #expect(read["mono"] == .string("ui-monospace, monospace"))
    }

    @Test func thePageCannotReachOurScripts() async throws {
        let design = try await open("hostile.html")
        _ = try await results(design)
        let ours: String? = await design.run("typeof results + typeof forge")
        #expect(ours == "undefinedundefined")
        // What it did to its own functions is not done to ours.
        let marked = try await open(
            html: """
                <p data-strata-revision=2>a</p><p data-strata-revision=2>b</p><p data-strata-revision=1>c</p>
                <script>
                document.querySelectorAll = () => { throw 1; };
                Object.defineProperty(Document.prototype, "querySelectorAll", { value: () => [] });
                CSSStyleSheet.prototype.replaceSync = () => { throw 1; };
                </script>
                """)
        #expect(await marked.run("document.querySelectorAll('p').length") == 3)
        // The theme's is still there.
        #expect(
            await page(marked, "getComputedStyle(document.documentElement).getPropertyValue('--strata-text')")
                == "#cdd6f4")
    }

    @Test func aPageThatIsBusyForGoodIsSaidNotToAnswer() async throws {
        DesignPage.patience = .milliseconds(600)
        defer { DesignPage.patience = .seconds(5) }
        let design = DesignPage(rules: try await DesignPage.rules(), theme: Theme(), name: "x.html")
        window.contentView = design.view
        #expect(await design.show(Data("<script>while (true) {}</script>".utf8)) == .failed("it does not answer."))
        // Something in it that does not end keeps nothing waiting.
        let slow = try await open(html: "<p>x</p><script>setInterval(() => {}, 1)</script>")
        #expect(await slow.show(Data("y".utf8)) == .shown)
    }
}
}
