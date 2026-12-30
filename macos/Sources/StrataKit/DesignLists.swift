import AppKit
import UniformTypeIdentifiers

/// The designs to show again: in the palette, and in a session's menu.

extension DesignRecord {
    /// Why it cannot be opened.
    var refusal: String? { missing ? "\(path) is gone from the worktree. Shift+Del forgets it." : nil }
}

extension Entry {
    static let designs = Entry(
        .designs, "Open design…", extra: "design mockup html notes designs", hint: "agents")

    /// In their order, as shell/palette/designs.js has them.
    static func designs(_ designs: [DesignRecord], _ projects: [Project], now: Date) -> [Entry] {
        designs.map { design in
            let project = projects.first { $0.id == design.project }?.name
            func join(_ parts: [String?], _ separator: String) -> String {
                parts.compactMap(\.self).filter { !$0.isEmpty }.joined(separator: separator)
            }
            return Entry(
                .design(design), design.name, extra: join([design.session, project, design.path], " "),
                hint: join(
                    [
                        design.missing ? "file gone" : design.shown ? "shown" : nil,
                        design.session.isEmpty ? design.agent : design.session, project,
                        age(design.lastOpenedAt, now: now),
                    ], " · "))
        }
    }
}

/// A session's "Open design…": its own designs, and any other page in its
/// worktree.
enum DesignMenu {
    static func menu(
        _ designs: [DesignRecord], for title: String, now: Date = .now,
        onPick: @escaping (DesignRecord) -> Void, onOther: @escaping () -> Void
    ) -> NSMenu {
        let menu = NSMenu()
        menu.autoenablesItems = false
        menu.addItem(.sectionHeader(title: "Open a design for \(title)"))
        for design in designs {
            let about =
                (design.missing ? "File gone · " : design.shown ? "Shown · " : "") + design.path + " · "
                + Entry.age(design.lastOpenedAt, now: now)
            let item = Pick.item(
                Choice(value: "", label: design.name, about: about), isOn: design.shown
            ) { onPick(design) }
            item.isEnabled = !design.missing
            menu.addItem(item)
        }
        menu.addItem(
            Pick.item(
                Choice(value: "", label: "Other file…", about: "An .html file in its worktree"), isOn: false,
                run: onOther))
        return menu
    }

    /// Asks for a page in `worktree`.
    static func file(in worktree: String, on window: NSWindow) async -> String? {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.html]
        // Designs are in .strata.
        panel.showsHiddenFiles = true
        let designs = worktree + "/.strata/design"
        let start = FileManager.default.fileExists(atPath: designs) ? designs : worktree
        panel.directoryURL = URL(filePath: start, directoryHint: .isDirectory)
        panel.message = "An .html file in this session's worktree"
        panel.prompt = "Open"
        guard await panel.beginSheetModal(for: window) == .OK else { return nil }
        return panel.url?.path
    }
}

extension AgentWindow {
    /// Lists `agent`'s designs under the window's header.
    func openDesign(of agent: Agent) {
        guard let id = agent.id, agent.isHosted, let worktree = agent.worktree else { return }
        let tab = AgentModel.Tab.agent(id)
        if model.selected != tab { model.select(tab) }
        model.say(nil, on: tab)
        Task {
            let designs: [DesignRecord]
            do {
                designs = try await model.backend.designs(of: id)
            } catch {
                return model.say(text(of: error), on: tab)
            }
            // Not over what the user went on to.
            guard isKeyWindow, attachedSheet == nil, model.selected == tab, let view = contentView else { return }
            let menu = DesignMenu.menu(designs, for: agent.title ?? agent.name ?? "this session") { [model] design in
                model.attempt(on: tab) { try await $0.open(design: design.id, of: id) }
            } onOther: { [weak self] in
                Task {
                    guard let self, let path = await DesignMenu.file(in: worktree, on: self) else { return }
                    self.model.attempt(on: tab) { try await $0.open(designAt: path, of: id) }
                }
            }
            let y: CGFloat = 100
            menu.popUp(
                positioning: nil, at: NSPoint(x: 16, y: view.isFlipped ? y : view.bounds.height - y), in: view)
        }
    }
}
