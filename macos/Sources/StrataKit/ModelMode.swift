import AppKit
import SwiftUI

/// What an agent's model and permission mode are asked of.
public protocol ModeBackend: AnyObject {
    func set(model: String, of agent: String) async throws -> Applied
    /// `confirmed`: the user agreed to Bypass.
    func set(mode: String, of agent: String, confirmed: Bool) async throws -> Applied
    /// What a project's new sessions start on; `none` leaves it to Claude
    /// Code's settings.
    func setDefault(model: String, of project: Int) async throws
    func setDefault(mode: String, of project: Int) async throws
}

/// What a change of model or mode came to.
public nonisolated struct Applied: Decodable, Equatable, Sendable {
    var model: String?
    var mode: String?
    /// `session`, or `nextStart` once its next prompt starts it again.
    var applied: String?

    var waits: Bool { applied == "nextStart" }
}

extension Daemon: ModeBackend {
    private nonisolated struct Mode: Encodable {
        var id: String
        var mode: String
        var confirm: Bool
    }

    private nonisolated struct Default: Encodable {
        var project: Int
        var model: String?
        var mode: String?
    }

    public func set(model: String, of agent: String) async throws -> Applied {
        try await call("agent.model", ["id": agent, "model": model])
    }

    public func set(mode: String, of agent: String, confirmed: Bool) async throws -> Applied {
        try await call("agent.mode", Mode(id: agent, mode: mode, confirm: confirmed))
    }

    public func setDefault(model: String, of project: Int) async throws {
        try await run("project.defaultModel", Default(project: project, model: model))
    }

    public func setDefault(mode: String, of project: Int) async throws {
        try await run("project.defaultMode", Default(project: project, mode: mode))
    }
}

/// An entry of a menu of values.
nonisolated struct Choice: Equatable {
    var value: String
    var label: String
    var about: String?
    /// It lets Claude Code act without asking.
    var warns = false
}

/// The permission modes and models, in the words Linux uses
/// (shell/agents/ModelMode.qml).
nonisolated enum Choices {
    static let bypass = "bypassPermissions"

    static let modes = [
        Choice(value: "default", label: "Ask", about: "Asks before every tool that needs permission."),
        Choice(
            value: "acceptEdits", label: "Accept edits",
            about: "Edits in the worktree go ahead; anything else still asks."),
        Choice(
            value: "plan", label: "Plan",
            about: "Reads and plans; changes nothing until the plan is approved."),
        Choice(
            value: "auto", label: "Auto",
            about: "Claude Code's classifier approves or denies each tool call; you are asked only about "
                + "what it leaves to you.", warns: true),
        Choice(
            value: "dontAsk", label: "Don't ask",
            about: "Never asks: anything your rules do not already allow is denied."),
        Choice(
            value: bypass, label: "Bypass",
            about: "Runs every tool without asking. Asks you to confirm.", warns: true),
    ]

    /// The aliases Claude Code takes.
    private static let aliases = [
        "opus", "sonnet", "haiku", "fable", "best", "opusplan", "opus[1m]", "sonnet[1m]",
    ]

    static let models =
        [Choice(value: "default", label: "Default model", about: "Claude Code's default, from your settings")]
        + named

    private static let named = aliases.map {
        Choice(value: $0, label: AgentStatus.model($0), about: $0)
    }

    static let projectModels =
        [
            Choice(
                value: "none", label: "Claude Code's default",
                about: "No project default: your settings decide.")
        ] + named

    /// Any but Bypass, which is confirmed for each agent.
    static let projectModes =
        [
            Choice(
                value: "none", label: "Claude Code's settings",
                about: "No project default: your permissions.defaultMode decides.")
        ] + modes.filter { $0.value != bypass }

    static func mode(_ value: String?) -> Choice {
        let value = value ?? "default"
        return modes.first { $0.value == value } ?? Choice(value: value, label: value)
    }

    /// What Shift+Tab goes to, as in Claude Code: never into Auto, Don't ask
    /// or Bypass, and from those back to Ask.
    static func mode(after value: String?) -> String {
        let cycle = ["default", "acceptEdits", "plan"]
        guard let index = cycle.firstIndex(of: value ?? "default") else { return "default" }
        return cycle[(index + 1) % cycle.count]
    }

    /// What the link beside a new agent's controls says.
    static func defaults(model: String?, mode: String?, isPicked: Bool) -> String {
        let names = [model.map { AgentStatus.model($0) }, mode.map { Self.mode($0).label }].compactMap(\.self)
        if names.isEmpty { return "· set project defaults" }
        if !isPicked {
            return names.count > 1
                ? "· the project's defaults · change" : "· the project's default · change"
        }
        return (names.count > 1 ? "· project defaults: " : "· project default: ")
            + names.joined(separator: ", ")
    }
}

// MARK: The model's part

extension AgentModel {
    /// The model of a tab's agent, or of the one it would start.
    var chosenModel: String? {
        selected == .new ? newModel ?? projectModel : agent?.model
    }

    var chosenMode: String? {
        guard let agent else { return newMode ?? projectMode }
        return agent.id.flatMap { askedModes[$0] } ?? agent.permissionMode
    }

    var defaultsText: String {
        Choices.defaults(
            model: projectModel, mode: projectMode,
            isPicked: projectModel != nil && newModel != nil || projectMode != nil && newMode != nil)
    }

    func choose(model: String, on tab: Tab) {
        guard tab != .new else {
            // The default is not a pick of its own: anything else is sent,
            // and wins over it.
            newModel = model == projectModel ?? "default" ? nil : model
            return
        }
        guard let id = agent(on: tab)?.id else { return }
        attempt(on: tab) {
            let result = try await $0.set(model: model, of: id)
            if result.waits { self.note("\(AgentStatus.model(result.model)) from its next prompt", on: tab) }
        }
    }

    /// Bypass asks the user first.
    func choose(mode: String, on tab: Tab) {
        guard mode == Choices.bypass else { return set(mode: mode, on: tab, confirmed: false) }
        guard !isConfirming else { return }
        isConfirming = true
        let (id, title) = (agent(on: tab)?.id, agent(on: tab)?.title)
        Task {
            let agreed = await onBypass(tab == .new ? nil : title ?? "this agent")
            isConfirming = false
            // Agreed to for that one: the project's tab may have another now.
            if agreed, agent(on: tab)?.id == id { set(mode: mode, on: tab, confirmed: true) }
            if selected == tab { onFocus() }
        }
    }

    private func set(mode: String, on tab: Tab, confirmed: Bool) {
        guard tab != .new else {
            newMode = mode == projectMode ?? "default" ? nil : mode
            return
        }
        guard let agent = agent(on: tab), agent.isHosted, let id = agent.id else { return }
        let isRunning = askedModes[id] != nil
        askedModes[id] = mode
        // Pressed again before the first was done: the last one counts.
        guard !isRunning else {
            confirmedModes[id] = confirmed
            return
        }
        confirmedModes[id] = confirmed
        attempt(on: tab) { backend in
            defer {
                self.askedModes[id] = nil
                self.confirmedModes[id] = nil
            }
            var sent: String?
            while let wanted = self.askedModes[id], wanted != sent {
                sent = wanted
                let result = try await backend.set(
                    mode: wanted, of: id, confirmed: self.confirmedModes[id] ?? false)
                if result.waits {
                    self.note("\(Choices.mode(result.mode).label) from its next prompt", on: tab)
                }
            }
        }
    }

    /// Shift+Tab.
    func cycleMode() {
        if let agent, !agent.isHosted { return }
        guard selected == .new || agent != nil else { return }
        choose(mode: Choices.mode(after: chosenMode), on: selected)
    }

    func choose(defaultModel model: String) {
        attempt { [project] in try await $0.setDefault(model: model, of: project) }
    }

    func choose(defaultMode mode: String) {
        attempt { [project] in try await $0.setDefault(mode: mode, of: project) }
    }
}

// MARK: Controls

/// What a menu item runs. The item keeps it.
private final class Pick: NSObject {
    private let run: () -> Void
    init(_ run: @escaping () -> Void) { self.run = run }

    @objc private func pick() { run() }

    static func item(_ choice: Choice, isOn: Bool, run: @escaping () -> Void) -> NSMenuItem {
        let item = NSMenuItem(title: choice.label, action: #selector(pick), keyEquivalent: "")
        let pick = Pick(run)
        item.target = pick
        item.representedObject = pick
        item.subtitle = choice.about
        item.state = isOn ? .on : .off
        if choice.warns {
            item.attributedTitle = NSAttributedString(
                string: choice.label,
                attributes: [.foregroundColor: NSColor.systemOrange, .font: NSFont.menuFont(ofSize: 0)])
        }
        return item
    }
}

/// The menus of models and modes, as the system draws them.
struct ChoiceMenus {
    let model: AgentModel

    func models() -> NSMenu {
        let (tab, id) = (model.selected, model.agent?.id)
        return models(Choices.models, current: model.chosenModel ?? "default") {
            if model.agent(on: tab)?.id == id { model.choose(model: $0, on: tab) }
        }
    }

    func modes() -> NSMenu {
        let (tab, id) = (model.selected, model.agent?.id)
        return menu(Choices.modes, current: model.chosenMode ?? "default") {
            if model.agent(on: tab)?.id == id { model.choose(mode: $0, on: tab) }
        }
    }

    /// The project's two defaults, each a menu of its own.
    func defaults() -> NSMenu {
        let menu = NSMenu()
        menu.addItem(.sectionHeader(title: "New sessions in \(model.name) start with, unless you pick for one"))
        let models = NSMenuItem(title: "Model", action: nil, keyEquivalent: "")
        models.subtitle = model.projectModel.map { AgentStatus.model($0) } ?? "Claude Code's default"
        models.submenu = self.models(Choices.projectModels, current: model.projectModel ?? "none") {
            model.choose(defaultModel: $0)
        }
        let modes = NSMenuItem(title: "Permission mode", action: nil, keyEquivalent: "")
        modes.subtitle = model.projectMode.map { Choices.mode($0).label } ?? "Claude Code's settings"
        modes.submenu = defaultModes()
        menu.addItem(models)
        menu.addItem(modes)
        return menu
    }

    func defaultModes() -> NSMenu {
        menu(Choices.projectModes, current: model.projectMode ?? "none") { model.choose(defaultMode: $0) }
    }

    func models(
        _ choices: [Choice], current: String, _ pick: @escaping (String) -> Void
    ) -> NSMenu {
        let menu = menu(choices, current: current, pick)
        let isKnown = choices.contains { $0.value == current }
        menu.addItem(
            Pick.item(
                Choice(value: "", label: "Other…", about: isKnown ? nil : current), isOn: !isKnown
            ) {
                Task {
                    if let id = await model.onOtherModel(isKnown ? "" : current) { pick(id) }
                    model.onFocus()
                }
            })
        return menu
    }

    func menu(
        _ choices: [Choice], current: String, _ pick: @escaping (String) -> Void
    ) -> NSMenu {
        let menu = NSMenu()
        for choice in choices {
            menu.addItem(Pick.item(choice, isOn: choice.value == current) { pick(choice.value) })
        }
        return menu
    }
}

/// A click opens a menu under it. The menu is built then, and is not drawn
/// again while it is open, as SwiftUI's own would be each second.
struct MenuButton<Label: View>: View {
    let menu: () -> NSMenu
    @ViewBuilder let label: (_ isHovered: Bool) -> Label
    @State private var isHovered = false
    @State private var anchor = Anchor()

    final class Anchor { weak var view: NSView? }

    private struct Place: NSViewRepresentable {
        let anchor: Anchor
        func makeNSView(context: Context) -> NSView { NSView() }
        func updateNSView(_ view: NSView, context: Context) { anchor.view = view }
    }

    var body: some View {
        Button {
            guard let view = anchor.view else { return }
            let y = view.isFlipped ? view.bounds.maxY + 4 : -4
            menu().popUp(positioning: nil, at: NSPoint(x: 0, y: y), in: view)
        } label: {
            label(isHovered).contentShape(.rect)
        }
        .buttonStyle(.plain)
        .background(Place(anchor: anchor))
        .onHover { isHovered = $0 }
    }
}

/// `[Opus 5.5] [Ask]`, each of which opens its menu.
struct ModelMode: View {
    let model: AgentModel
    let theme: Theme

    var body: some View {
        let menus = ChoiceMenus(model: model)
        let mode = Choices.mode(model.chosenMode)
        let name = AgentStatus.model(model.chosenModel)
        HStack(spacing: 4) {
            MenuButton(menu: menus.models) { chip(name, isHovered: $0) }
                .help("The model")
                .accessibilityLabel("Model: \(name)")
            MenuButton(menu: menus.modes) { chip(mode.label, warns: mode.warns, isHovered: $0) }
                .help("The permission mode (⇧⇥)")
                .accessibilityLabel("Permission mode: \(mode.label)")
        }
    }

    private func chip(_ text: String, warns: Bool = false, isHovered: Bool) -> some View {
        let color = Color(hex: warns ? theme.warn : isHovered ? theme.foreground : theme.text2)
        return Text(text).font(.system(size: 12, design: .monospaced)).lineLimit(1)
            .foregroundStyle(color)
            .padding(.horizontal, 8).padding(.vertical, 2)
            .background(
                warns ? color.opacity(0.12) : isHovered ? Color(hex: theme.surfaceHigh) : .clear,
                in: .rect(cornerRadius: 4)
            )
            .overlay {
                RoundedRectangle(cornerRadius: 4)
                    .strokeBorder(warns ? color : Color(hex: theme.surfaceHigh))
            }
    }
}

/// What a new agent starts with, and the project's defaults for it.
struct StartsWith: View {
    let model: AgentModel
    let theme: Theme

    var body: some View {
        HStack(spacing: 8) {
            Text("Starts with").foregroundStyle(Color(hex: theme.text3))
            ModelMode(model: model, theme: theme)
            MenuButton(menu: ChoiceMenus(model: model).defaults) { isHovered in
                Text(model.defaultsText)
                    .foregroundStyle(Color(hex: isHovered ? theme.foreground : theme.text3))
            }
        }
        .font(.system(size: 12, design: .monospaced))
        .lineLimit(1)
    }
}

// MARK: Questions

/// The window's own questions about them, as sheets.
enum ModeQuestions {
    /// Whether to turn on Bypass, for a session or for a new agent. Enter
    /// and Esc both keep the mode as it was.
    static func bypass(for title: String?, on window: NSWindow) async -> Bool {
        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = title.map { "Turn on Bypass for \($0)?" } ?? "Start the new agent in Bypass?"
        alert.informativeText =
            "Claude Code will run every tool without asking, including commands and edits, in this agent's "
            + "worktree. strata will not be asked about anything it does until you change the mode back."
            + (title == nil
                ? ""
                : "\n\nA session that did not start in Bypass restarts for it: it stops now and resumes in "
                    + "Bypass at its next prompt. While a turn runs, stop it first.")
        alert.addButton(withTitle: "Cancel")
        alert.addButton(withTitle: "Turn on Bypass").hasDestructiveAction = true
        alert.buttons[1].keyEquivalent = ""
        // A button has one key, and AppKit gives this one Esc for its title.
        // Return, pressed without reading, must not leave it waiting either.
        let cancel = alert.buttons[0]
        cancel.keyEquivalent = "\r"
        let sheet = alert.window
        let monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
            guard event.window === sheet, event.charactersIgnoringModifiers == "\u{1B}" else { return event }
            cancel.performClick(nil)
            return nil
        }
        defer { monitor.map(NSEvent.removeMonitor) }
        return await alert.beginSheetModal(for: window) == .alertSecondButtonReturn
    }

    static func model(_ current: String, on window: NSWindow) async -> String? {
        let alert = NSAlert()
        alert.messageText = "Which model?"
        alert.informativeText = "A full model id."
        let field = NSTextField(string: current)
        field.placeholderString = "claude-opus-5-5"
        field.frame.size = NSSize(width: 260, height: 24)
        alert.accessoryView = field
        alert.addButton(withTitle: "Use")
        alert.addButton(withTitle: "Cancel")
        alert.window.initialFirstResponder = field
        guard await alert.beginSheetModal(for: window) == .alertFirstButtonReturn else { return nil }
        let id = field.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        return id.isEmpty ? nil : id
    }
}
