import Foundation

/// One thing the palette offers.
public struct Entry: Equatable, Identifiable {
    public enum Target: Equatable {
        case project(Project)
        case window(Window)
        case app(App)
        case action(SystemAction)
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
        case .path: nil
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
        // Home is every workspace that is no project's.
        hint =
            if let project, !project.home { project.name } else { "workspace \(window.workspace)" }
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
