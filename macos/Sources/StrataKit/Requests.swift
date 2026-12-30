import Foundation
import Observation

/// What the user says to a request.
public nonisolated struct RequestAnswer: Encodable, Equatable, Sendable {
    enum Decision: String, Encodable { case allow, allowAlways, deny, approvePlan }

    var id: Item.Number
    var decision: Decision?
    /// With a denial, for the agent.
    var reason: String?
    /// To a question that asks one thing, or with a plan's approval.
    var text: String?
    /// One per question, in order.
    var answers: [String]?
    var pullRequest: Bool?
    var codeReview: Bool?
    /// The design's notes the user saw. The daemon refuses an approval that
    /// does not name just those there are.
    var notes: [Int]?
}

/// What approving a plan asks for besides.
public nonisolated struct Approval: Decodable, Equatable, Sendable {
    var pullRequest: Bool
    var codeReview: Bool
    /// The user's own text goes instead, whatever is chosen.
    var custom: Bool
}

/// A request that waits for the user, and what they have done about it.
@Observable
final class RequestModel {
    enum Kind { case permission, question, plan, design }

    /// Part of a tool's input.
    nonisolated struct Field: Equatable {
        var name: String
        var value: String
    }

    static var retry = Duration.seconds(3)

    let agent: String
    let request: Item.Request
    let kind: Kind

    /// The input whole, once asked for.
    private(set) var full: FullCall?
    private(set) var isFetching = false
    private(set) var fetchError: String?
    private(set) var isAnswering = false
    private(set) var error: String?
    /// The options chosen, by question.
    private(set) var choices: [[String]]
    var isGivingReason = false
    /// The reason's field takes the keyboard when it is next drawn.
    @ObservationIgnored var takesKeyboard = false
    var reason = ""
    var approval: Approval?
    /// The plan's text was opened or hidden.
    private var showsText: Bool?

    @ObservationIgnored private let designs: ShownDesigns
    @ObservationIgnored private let backend: any AgentBackend
    /// The keyboard goes back to the reply box.
    @ObservationIgnored var onDone: () -> Void = {}
    /// A plan is answered with what the reply box holds.
    @ObservationIgnored var onPlan: (_ approve: Bool) -> Void = { _ in }
    /// Brings the design's window to the front. Whether there is one.
    @ObservationIgnored var onDesign: () -> Bool = { false }

    init(
        _ request: Item.Request, of agent: String, backend: any AgentBackend,
        designs: ShownDesigns = ShownDesigns()
    ) {
        self.request = request
        self.designs = designs
        self.agent = agent
        self.backend = backend
        kind =
            switch request.kind {
            case "question": .question
            case "plan": .plan
            case "design": .design
            default: .permission
            }
        choices = (request.questions ?? []).map { _ in [] }
    }

    // MARK: What it asks

    var questions: [Item.Request.Question] { request.questions ?? [] }

    /// The reply box can answer it.
    var isOneQuestion: Bool { kind == .question && questions.count == 1 }

    /// A click on one option answers it all.
    var isOneChoice: Bool { isOneQuestion && questions[0].multiSelect != true }

    var takesChoices: Bool { kind == .question && !isOneChoice }
    var hasChosen: Bool { !choices.isEmpty && !choices.contains(where: \.isEmpty) }

    /// The page to approve. A design that is opened while the plan waits
    /// takes its place, and stays it when it is closed.
    private var page: ShownDesigns.Page? {
        guard kind == .plan else { return nil }
        return designs.plans[request.id.text] ?? .init(request)
    }

    var planPath: String? { page?.path.flatMap { $0.isEmpty ? nil : $0 } }
    var isOwnDesign: Bool { page?.isOwn == true }

    /// The page, while it is the design the agent shows. A plan's own page
    /// has one name for every plan: it must have been written from this one.
    var shownPlan: Design? {
        guard let path = planPath, let design = designs.all[agent], design.path == path,
            isOwnDesign || design.planRequest.map(String.init) == request.id.text
        else { return nil }
        return design
    }

    /// The notes that go with the answer: those on the design the agent
    /// shows, which the bar above the reply box has.
    var notes: [Design.Note] { kind == .plan ? designs.all[agent]?.notes ?? [] : [] }

    /// There is a page, and no window with it.
    var hidesPage: Bool { planPath != nil && (shownPlan == nil || !designs.windows.contains(agent)) }

    /// The plan is on its card as text: only when asked for, where there is
    /// a page with all of it.
    var isTextOpen: Bool {
        showsText ?? (planPath == nil || !isOwnDesign && request.truncated == true)
    }

    var hasPlanText: Bool {
        kind == .plan && input?.string(at: "plan")?.contains { !$0.isWhitespace } == true
    }

    /// The user was given what they approve, as it is now: the page is loaded
    /// in its window, or the text is on the card.
    var canApprove: Bool {
        guard kind == .plan else { return false }
        let isSeen = shownPlan.map(designs.isSeen) ?? false
        if isOwnDesign { return isSeen && isWhole }
        return isSeen && request.truncated != true || isTextOpen && hasPlanText && isWhole
    }

    /// Why a plan that is whole can't be approved yet.
    var whyNot: String? {
        guard kind == .plan, isWhole, !canApprove else { return nil }
        let what = isOwnDesign ? "design" : "plan"
        if planPath == nil {
            return "It has no text and no design is open, so there is nothing to approve. Open its design "
                + "from the palette, or keep planning."
        }
        if page?.closed != nil { return "The design was closed. Show it again before approving it." }
        return hidesPage ? "See the \(what) before approving it." : "The \(what)'s page is not loaded yet."
    }

    private var input: JSON? { fullInput ?? request.input }

    /// The input as the transcript has it. Claude Code may keep a plan in a
    /// file and leave it out there: that is not the input whole.
    private var fullInput: JSON? {
        guard let input = full?.input, input != .null,
            kind != .plan || input.string(at: "plan") != nil
        else { return nil }
        return input
    }

    /// It was fetched, and is not there.
    var isMissing: Bool { full != nil && fullInput == nil }

    /// What it runs, and the rest of the input: all of it, since the user
    /// allows all of it.
    var shown: (main: String, rest: [Field]) {
        guard let input, input != .null else { return (request.target ?? "", []) }
        if kind == .plan, let plan = input.string(at: "plan") { return (plan, []) }
        if request.target != nil {
            let keys = ["command", "file_path", "notebook_path", "url", "query", "pattern"]
            if let key = keys.first(where: { input.string(at: $0) != nil }) {
                var rest: [Field] = []
                if case .object(let fields) = input {
                    rest = fields.filter { $0.key != key }.sorted { $0.key < $1.key }
                        .map { Field(name: $0.key, value: $0.value.pretty) }
                }
                return (input.string(at: key) ?? "", rest)
            }
        }
        return (input.pretty, [])
    }

    /// What approving the plan allows besides it.
    var planExtra: String? {
        guard kind == .plan, hasPlanText || planPath != nil else { return nil }
        return input?.without(["plan"])?.pretty
    }

    /// Nothing was cut from what is shown.
    var isWhole: Bool { request.truncated != true || (fullInput != nil && full?.truncated != true) }
    var hidesText: Bool { request.hiddenChars == true || full?.hiddenChars == true }
    /// What is shown is all that runs. Nothing else may be allowed.
    var isSeenInFull: Bool { isWhole && !hidesText }

    // MARK: From the user

    /// `tries` more when the call is not in the transcript yet.
    func fetch(tries: Int = 0) {
        guard !isFetching, let call = request.toolUseId else { return }
        isFetching = true
        fetchError = nil
        Task {
            defer { isFetching = false }
            for left in (0...tries).reversed() {
                do {
                    full = try await backend.whole(call: call, of: agent)
                    return
                } catch let error as CallError where error.code == -32001 {
                    fetchError = "The full input is not in the transcript yet; try again in a moment."
                    if left > 0 { try? await Task.sleep(for: .seconds(1)) }
                } catch {
                    fetchError = text(of: error)
                    return
                }
            }
        }
    }

    func loadApproval() {
        Task { [weak self, backend, agent] in
            // Again while the plan waits: approving goes by the defaults, and
            // the user should see them.
            while self != nil {
                if let approval = try? await backend.approval(of: agent) {
                    self?.approval = approval
                    return
                }
                try? await Task.sleep(for: Self.retry)
            }
        }
    }

    func allow(always: Bool = false) {
        guard isSeenInFull, kind == .permission else { return }
        answer(RequestAnswer(id: request.id, decision: always ? .allowAlways : .allow))
    }

    /// Lets the agent show its design.
    func open() {
        guard kind == .design else { return }
        answer(RequestAnswer(id: request.id, decision: .allow))
    }

    func toggleText() { showsText = !isTextOpen }

    /// Shows the plan's page as the agent's design.
    func showPlan() {
        guard let page, let path = planPath else { return }
        error = nil
        // Only its window is out of sight.
        if shownPlan != nil, onDesign() { return }
        Task {
            do {
                if let closed = page.closed {
                    try await backend.open(design: closed.design, of: agent)
                } else {
                    try await backend.open(designAt: path, of: agent)
                }
            } catch {
                self.error = text(of: error)
            }
        }
        onDone()
    }

    func deny() { answer(RequestAnswer(id: request.id, decision: .deny)) }

    func denyWithReason() {
        let reason = reason.trimmingCharacters(in: .whitespacesAndNewlines)
        answer(RequestAnswer(id: request.id, decision: .deny, reason: reason.isEmpty ? nil : reason))
        dropReason()
    }

    func giveReason() {
        takesKeyboard = true
        isGivingReason = true
    }

    func dropReason() {
        isGivingReason = false
        reason = ""
        onDone()
    }

    func choose(_ label: String, of question: Int) {
        guard !isAnswering else { return }
        if questions[question].multiSelect != true {
            choices[question] = [label]
        } else if let index = choices[question].firstIndex(of: label) {
            choices[question].remove(at: index)
        } else {
            choices[question].append(label)
        }
        if isOneChoice { sendChoices() }
    }

    func sendChoices() {
        guard hasChosen else { return }
        answer(RequestAnswer(id: request.id, answers: choices.map { $0.joined(separator: ", ") }))
    }

    private func answer(_ answer: RequestAnswer) {
        guard !isAnswering else { return }
        Task {
            do {
                if try await send(answer) == false { error = "Already answered elsewhere." }
            } catch {
                self.error = text(of: error)
            }
        }
        onDone()
    }

    /// Whether it was this that answered it.
    func send(_ answer: RequestAnswer) async throws -> Bool {
        isAnswering = true
        error = nil
        defer { isAnswering = false }
        return try await backend.answer(answer)
    }
}

/// A message from another session that waits for the user.
@Observable
final class HeldModel {
    let agent: String
    let held: Item.Held
    private(set) var isDelivering = false
    private(set) var failure: String?

    @ObservationIgnored private let backend: any AgentBackend
    @ObservationIgnored var onDone: () -> Void = {}
    @ObservationIgnored var onLeave: () -> Void = {}

    init(_ held: Item.Held, of agent: String, backend: any AgentBackend) {
        self.held = held
        self.agent = agent
        self.backend = backend
    }

    var canDeliver: Bool { held.canDeliver != false }

    var why: String {
        var why =
            switch held.cause {
            case "mode-mismatch": "It comes from a session in a different permission mode."
            case "no-mode-asserted": "Its sender didn't say which permission mode it runs in."
            case "bypass-default": "This session bypasses permission prompts."
            case "mode-unknown": "This session's permission mode isn't known yet."
            case "explicit-setting": "crossSessionInbound is set to hold."
            case "managed-setting": "Managed settings set crossSessionInbound to hold."
            case "repo-setting": "This project's settings set crossSessionInbound to hold."
            case "invalid-setting": "crossSessionInbound has an invalid value."
            default: "This session's settings hold messages from other sessions."
            }
        if held.expires == true {
            why += " Unless it is delivered, Claude Code drops it in a few minutes."
        }
        if !canDeliver {
            why += " It can't be delivered from here: change the setting to let it in."
        }
        return why
    }

    func deliver() {
        guard canDeliver, !isDelivering else { return }
        isDelivering = true
        failure = nil
        onDone()
        Task {
            do {
                switch try await backend.deliver(held: held.key, to: agent) {
                case "waiting": failure = "It will be delivered when the session has room for it."
                case "not-decidable":
                    failure = "A setting holds it now: it stays held."
                    isDelivering = false
                default: break
                }
            } catch {
                failure = text(of: error)
                isDelivering = false
            }
        }
    }
}
