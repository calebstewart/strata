import AppKit
import Observation
import WebKit

/// A design's window: the page, and what is said around it.
@Observable
final class DesignModel {
    /// A write is often several events, and the agent opens the file again
    /// just after: one reload for all.
    static var settling = Duration.milliseconds(150)

    let agent: String
    private(set) var design: Design
    var project: String?
    /// The blocks changed in this revision are outlined.
    private(set) var showsChanges = false
    private(set) var changes = 0
    /// Why the page is not there.
    private(set) var problem: String?
    /// What did not work, for the footer.
    private(set) var status: String?
    /// `nil` before the first one is made.
    private(set) var page: DesignPage?

    @ObservationIgnored private let backend: any DesignBackend
    @ObservationIgnored private let shown: ShownDesigns
    @ObservationIgnored private let theme: Theme
    @ObservationIgnored private var loading: Task<Void, Never>?
    @ObservationIgnored private var watch: FileWatch?
    /// Where the page was, for the one that takes its place.
    @ObservationIgnored private var place: CGPoint?

    init(_ design: Design, backend: any DesignBackend, shown: ShownDesigns, theme: Theme) {
        agent = design.agent
        self.design = design
        self.backend = backend
        self.shown = shown
        self.theme = theme
        reload()
    }

    func update(_ design: Design) {
        let old = self.design
        guard design != old else { return }
        self.design = design
        if design.file != old.file || design.worktree != old.worktree || design.remote != old.remote
            || design.rev != old.rev || design.lastOpenedAt != old.lastOpenedAt
        {
            if design.file != old.file { place = .zero }
            reload(after: Self.settling)
        }
    }

    /// Reads the file again, and shows it where the last one was scrolled to.
    func reload(after delay: Duration = .zero) {
        // Until then it may not be what the agent asks to have approved.
        shown.set(loaded: nil, for: agent)
        loading?.cancel()
        loading = Task { [weak self] in
            if delay != .zero { try? await Task.sleep(for: delay) }
            guard !Task.isCancelled else { return }
            await self?.load()
        }
    }

    func close() {
        loading?.cancel()
        watch = nil
        page = nil
        shown.set(loaded: nil, for: agent)
    }

    private func load() async {
        let design = design
        if place == nil { place = await page?.scrolled() }
        guard !Task.isCancelled else { return }
        // Before it is read, or a change right after would be missed.
        watch = FileWatch(design.file) { [weak self] in self?.reload(after: Self.settling) }
        do {
            let text = try await Self.read(design)
            if !design.remote, let why = DesignPage.cannotConfine {
                log(why)
                throw DesignFile.Refusal(
                    why: "this version of WebKit can't keep it off the network. Press Allow to show it anyway.")
            }
            let rules = design.remote ? nil : try await DesignPage.rules()
            guard !Task.isCancelled else { return }
            var page = page
            if page?.isRemote != design.remote { page = make(rules, design) }
            guard let page else { return }
            problem = nil
            self.page = page
            switch await page.show(text, at: place) {
            case .replaced: return
            case .failed(let why): throw DesignFile.Refusal(why: why)
            case .shown: place = nil
            }
            guard !Task.isCancelled else { return }
            changes = await page.changes(in: design.rev)
            if showsChanges { await page.outline(design.rev, theme.attention) }
            guard !Task.isCancelled, problem == nil else { return }
            shown.set(loaded: design.lastOpenedAt, for: agent)
        } catch {
            guard !Task.isCancelled else { return }
            let why = (error as? DesignFile.Refusal)?.why ?? text(of: error)
            log("cannot show \(design.file): \(why)")
            fail("Cannot show \(design.path): \(why)")
        }
    }

    @concurrent private nonisolated static func read(_ design: Design) async throws -> Data {
        try DesignFile.read(design.file, in: design.worktree)
    }

    private func make(_ rules: WKContentRuleList?, _ design: Design) -> DesignPage {
        let page = DesignPage(rules: rules, theme: theme, name: (design.path as NSString).lastPathComponent)
        page.onCrash = { [weak self, weak page] in
            guard let self, let page, self.page === page else { return }
            self.loading?.cancel()
            self.fail("The page's renderer stopped.")
        }
        return page
    }

    /// Reload makes another page: this one may not answer.
    private func fail(_ why: String) {
        problem = why
        page = nil
        changes = 0
        shown.set(loaded: nil, for: agent)
    }

    // MARK: From the user

    func allowRemote() {
        attempt { [agent] in try await $0.allowRemote(of: agent) }
    }

    func toggleChanges() {
        showsChanges.toggle()
        Task { await page?.outline(showsChanges ? design.rev : nil, theme.attention) }
    }

    private func attempt(_ call: @escaping @MainActor (any DesignBackend) async throws -> Void) {
        status = nil
        Task {
            do {
                try await call(backend)
            } catch {
                status = text(of: error)
            }
        }
    }
}
