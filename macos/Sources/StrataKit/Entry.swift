import Foundation

/// One thing the palette offers.
public struct Entry: Equatable, Identifiable {
    public enum Target: Equatable {
        case project(Project)
        case window(Window)
        case app(App)
        case action(SystemAction)
        /// Shows the clipboard's history.
        case clipboard
        case clearClipboard
        case clip(Clip)
        /// What was typed, to start.
        case timer(TimerRequest)
        case cancelTimer(RunningTimer)
        case awake(AwakeSwitch)
        case session(Session)
        /// Asks for its prompt.
        case newAgent(Project)
        /// Shows the project's own tab.
        case intake(Project)
        case reopen(ClosedSession)
        /// Searches what was said.
        case conversations
        /// Its state's colour, while it is open.
        case hit(Hit, Session.Tone?)
        /// Lists the designs sessions have opened.
        case designs
        case design(DesignRecord)
        /// A typed path, to open as a project.
        case path(String)
    }

    public var target: Target
    public var label: String
    /// Also searched, for less.
    public var extra = ""
    /// Shown at the end of the row.
    public var hint = ""

    public var id: String {
        switch target {
        case .project(let project): "project \(project.id)"
        case .window(let window): "window \(window.address)"
        case .app(let app): "app \(app.url.path)"
        case .action(let action): "action \(action.rawValue)"
        case .clipboard: "action clipboard-history"
        case .clearClipboard: "action clipboard-clear"
        case .clip(let clip): "clip \(clip.id)"
        case .timer: "timer"
        case .cancelTimer(let timer): "timer \(timer.id)"
        case .awake(let which): "action \(which.rawValue)"
        case .session(let session): "agent \(session.id)"
        case .newAgent(let project): "new-agent \(project.id)"
        case .intake(let project): "intake \(project.id)"
        case .reopen(let closed): "reopen \(closed.agent)"
        case .conversations: "action history-search"
        case .hit(let hit, _): hit.idea.map { "idea \($0)" } ?? "hit \(hit.agent ?? "")"
        case .designs: "action design-list"
        case .design(let design): "design \(design.id)"
        case .path: "path"
        }
    }

    /// What its use is counted under, the same as in Linux's palette.
    var usage: (kind: String, key: String)? {
        switch target {
        case .project(let project): ("project", project.path)
        case .window(let window): ("window", window.app)
        case .app(let app): ("app", app.key)
        case .action(let action): ("action", action.rawValue)
        case .clipboard: ("action", "clipboard-history")
        case .clearClipboard: ("action", "clipboard-clear")
        case .awake(let which): ("action", which.rawValue)
        case .session(let session): ("agent", "go:" + session.id)
        case .reopen(let closed): ("action", "reopen:" + closed.agent)
        case .intake(let project): ("action", "intake:" + project.path)
        // Linux counts neither what only leads on.
        case .newAgent, .conversations, .designs: nil
        case .design, .clip, .timer, .cancelTimer, .hit, .path: nil
        }
    }

    init(_ project: Project) {
        target = .project(project)
        label = project.name
        extra = project.path
        hint = project.hint
    }

    init(_ window: Window, of project: Project?) {
        target = .window(window)
        label = window.title.isEmpty ? window.app : window.title
        extra = window.app
        // Home is every numbered workspace. The daemon's spaces belong to no
        // project (crates/strata-core-macos/src/project/space.rs).
        let space = "special:"
        hint =
            if let project, !project.home {
                project.name
            } else if window.workspace.hasPrefix(space) {
                String(window.workspace.dropFirst(space.count))
            } else {
                "workspace \(window.workspace)"
            }
    }

    init(_ app: App) {
        target = .app(app)
        label = app.name
        extra = app.alias
        hint = "app"
    }

    init(_ action: SystemAction) {
        target = .action(action)
        label = action.label
        extra = action.extra
        hint = "system"
    }

    init(_ target: Target, _ label: String, extra: String, hint: String = "") {
        self.target = target
        self.label = label
        self.extra = extra
        self.hint = hint
    }

    static let clipboard = [
        Entry(
            .clipboard, "Clipboard history", extra: "clipboard history paste copy clips",
            hint: "clipboard"),
        Entry(
            .clearClipboard, "Clear clipboard history",
            extra: "clipboard history forget clear clips", hint: "clipboard"),
    ]

    init(_ clip: Clip, now: Date) {
        self.init(.clip(clip), clip.label, extra: clip.search, hint: clip.hint(now: now))
    }

    init(_ request: TimerRequest, now: Date) {
        self.init(.timer(request), request.label(now: now), extra: "", hint: request.hint(now: now))
    }

    init(_ timer: RunningTimer, now: Date) {
        self.init(
            .cancelTimer(timer), "Cancel \(timer.isAlarm ? "alarm" : "timer"): \(timer.name)",
            extra: "timer alarm countdown cancel stop", hint: timer.hint(now: now))
    }

    /// It does something, rather than going somewhere.
    var isAction: Bool {
        switch target {
        case .action, .clipboard, .clearClipboard, .cancelTimer, .awake, .newAgent, .intake, .reopen,
            .conversations, .designs:
            true
        case .project, .window, .app, .path, .clip, .timer, .session, .hit, .design: false
        }
    }

    /// It takes a second Enter.
    var confirms: Bool {
        if case .action(let action) = target { action.confirms } else { false }
    }

    /// Opens what was typed, if that is an absolute path.
    init?(path query: String) {
        guard query.hasPrefix("/") || query.hasPrefix("~/") else { return nil }
        target = .path((query as NSString).expandingTildeInPath)
        label = "Open project \(query)"
    }
}

extension Project {
    /// Where the project is: in front, on another monitor, or closed.
    var hint: String {
        if active { return "here" }
        if let monitor { return "on \(monitor)" }
        if home { return "home" }
        if open { return "open" }
        return windows > 0 ? "closed · \(windows) hidden" : "closed"
    }
}
