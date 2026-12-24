// Canonical state: what every client shows after applying the same events.
// Lists are in the order their entries were committed. Text from the host is a
// `WireString`, so that two states are equal only byte for byte.

public struct SessionState: Equatable, Sendable, Codable {
    public var title: WireString?
    public var actors: [SessionActor] = []
    public var run: Run?
    /// Where the provider last began a session of its own that knows nothing of what is
    /// above: the sequence of that `run.starting`. Nil as long as there was nothing above
    /// that it could have known.
    public var freshStart: UInt64?
    /// Committed events before this one are missing: the sequence of the latest
    /// `history.lost`. So what is added up over the session is not whole.
    public var historyLost: UInt64?
    public var turns: [Turn] = []
    public var items: [Item] = []
    public var requests: [SessionRequest] = []
    public var unsupported: [Unsupported] = []

    public init() {}

    private enum CodingKeys: String, CodingKey {
        case title, actors, run, turns, items, requests, unsupported
        case freshStart = "fresh_start"
        case historyLost = "history_lost"
    }
}

/// What all turns of a session have used together. Nil for a number means that no turn has
/// reported it. A view says so, and never 0.
public struct TotalUsage: Equatable, Sendable, Codable {
    public struct Sum: Equatable, Sendable, Codable {
        public var value: UInt64
        /// Otherwise something is or may be missing, and it is at least this much.
        public var whole: Bool
    }

    public var inputTokens: Sum?
    public var cachedInputTokens: Sum?
    public var outputTokens: Sum?
    public var estimatedCostUSDMicros: Sum?

    private enum CodingKeys: String, CodingKey {
        case inputTokens = "input_tokens"
        case cachedInputTokens = "cached_input_tokens"
        case outputTokens = "output_tokens"
        case estimatedCostUSDMicros = "estimated_cost_usd_micros"
    }
}

/// Whether a tool is running, as a view says it.
public enum ToolState: Equatable, Sendable {
    case running, waitingForApproval, waitingForAnswer
    /// Its turn is over and nothing has said that it stopped.
    case stillRunningTurnEnded
    case ended(ItemOutcome)
}

extension SessionState {
    /// Adds up the turns. Nil before one has ended, because what it lacks may still come:
    /// a view then says that the usage is not known yet.
    public var totalUsage: TotalUsage? {
        guard turns.contains(where: { $0.outcome != nil }) else { return nil }
        return TotalUsage(
            inputTokens: sum { $0.inputTokens },
            cachedInputTokens: sum { $0.cachedInputTokens },
            outputTokens: sum { $0.outputTokens },
            estimatedCostUSDMicros: sum { $0.estimatedCostUSDMicros })
    }

    private func sum(_ number: (Usage) -> UInt64?) -> TotalUsage.Sum? {
        let largest = UInt64(StrictJSON.largest)
        var sum: UInt64?
        var whole = historyLost == nil
        for turn in turns {
            if let number = turn.usage.flatMap(number) {
                let (value, overflow) = number.addingReportingOverflow(sum ?? 0)
                let fits = !overflow && value <= largest
                sum = fits ? value : largest
                whole = whole && fits
            } else if turn.outcome != nil {
                whole = false
            }
            whole = whole && turn.usage?.partial != true && turn.outcome != .lost
        }
        return sum.map { TotalUsage.Sum(value: $0, whole: whole) }
    }

    /// Whether a tool of this turn may still be running: nothing has said that it
    /// ended, or what was said leaves that open.
    public func toolsMayRun(in turn: TurnID) -> Bool {
        items.contains { $0.turn == turn && $0.kind == .tool && ($0.outcome?.mayStillRun ?? true) }
    }

    /// The protocol gives an item no waiting state of its own: it is read from a
    /// pending request that names the item.
    public func toolState(_ item: Item) -> ToolState {
        if let outcome = item.outcome { return .ended(outcome) }
        if let turn = item.turn, turns.contains(where: { $0.id == turn && $0.outcome != nil }) {
            return .stillRunningTurnEnded
        }
        return switch requests.first(where: { $0.status == .pending && $0.item == item.id })?.ask {
        case .approval?: .waitingForApproval
        case .question?: .waitingForAnswer
        case nil: .running
        }
    }
}

public struct SessionActor: Equatable, Sendable, Codable {
    public var id: ActorID
    public var label: WireString
    public var can: [CommandKind]
    public var revoked: Bool
    /// The event that admitted the actor, or its latest `actor.fenced`. Each of
    /// the actor's commands names it.
    public var fence: EventID
}

public struct Run: Equatable, Sendable, Codable {
    public var id: UInt64
    public var label: WireString
    public var status: RunStatus
    /// Where the provider works, for a person to read. Never used as a path.
    public var directory: WireString?
    /// Nil when it is not known. No command changes it.
    public var mode: RunMode?
    /// Set if the host asked the provider to go on with its own session from an earlier
    /// run.
    public var continues: Continues?
    /// True while it is still starting after the time that the host allows for that,
    /// and nil otherwise. It changes nothing that anyone can do.
    public var delayed: Bool?
    public var capabilities: [String: Support]
    /// Nil when it is not known, like `approver`.
    public var sandbox: Sandbox?
    public var approver: Approver?
    public var provider: RunProvider?
    public var reason: RunEnd?
    public var exitCode: Int64?
    public var detail: WireString?

    private enum CodingKeys: String, CodingKey {
        case id, label, status, directory, mode, continues, delayed, capabilities, sandbox
        case approver, provider, reason, detail
        case exitCode = "exit_code"
    }
}

/// The same session of the provider, over more than one run. That does not say that it
/// knows every step: after a crash the last one can be missing there.
public struct Continues: Equatable, Sendable, Codable {
    /// Where this run began: the sequence of its `run.starting`.
    public var since: UInt64
    /// The provider has said that it goes on with that session. Until then nobody knows
    /// whether it knows what is above.
    public var confirmed: Bool
}

public struct Turn: Equatable, Sendable, Codable {
    public var id: TurnID
    public var run: UInt64
    /// Nil while the turn is active.
    public var outcome: TurnOutcome?
    public var detail: WireString?
    /// Every attempt to interrupt it, the latest last.
    public var interrupts: [InterruptState] = []
    /// The latest report. Nil as long as there is none.
    public var usage: Usage?
}

public struct InterruptState: Equatable, Sendable, Codable {
    public var by: ActorID
    public var command: CommandID
    public var dispatch: DispatchState?
    /// True once the host says that the turn still goes on some time after this. Otherwise nil.
    public var delayed: Bool?
}

public struct DispatchState: Equatable, Sendable, Codable {
    public var id: DispatchID
    public var status: DispatchStatus
    public var detail: WireString?
}

public struct Item: Equatable, Sendable, Codable, Identifiable {
    public var id: ItemID
    public var sequence: UInt64
    public var turn: TurnID?
    public var kind: ItemKind
    public var text: WireString
    public var operation: ToolOperation?
    public var outcome: ItemOutcome?
    public var stoppedBy: StoppedBy?
    public var exitCode: Int64?
    /// With `limit`, when the provider lifts it, in seconds since the Unix epoch. For
    /// display only. Nil when the provider has not said.
    public var resetsAt: UInt64?
    public var by: ActorID?
    public var command: CommandID?
    public var dispatch: DispatchState?

    private enum CodingKeys: String, CodingKey {
        case id, sequence, turn, kind, text, operation, outcome, by, command, dispatch
        case stoppedBy = "stopped_by"
        case exitCode = "exit_code"
        case resetsAt = "resets_at"
    }
}

public struct SessionRequest: Equatable, Sendable, Codable, Identifiable {
    public var id: RequestID
    public var revision: UInt64
    /// The sequence of the event that opened revision 1.
    public var sequence: UInt64
    public var turn: TurnID?
    public var item: ItemID?
    public var ask: Ask
    public var digest: WireString
    public var status: RequestStatus
    public var decision: Decision?
    public var reason: WithdrawReason?
}

public struct Decision: Equatable, Sendable, Codable {
    public var answer: Answer
    public var by: ActorID
    public var command: CommandID
    public var dispatch: DispatchState?
}

/// Events of one kind that this reader could not apply.
public struct Unsupported: Equatable, Sendable, Codable {
    public var kind: WireString
    public var skippable: Bool
    public var count: UInt64
    public var first: UInt64
    public var last: UInt64
}

/// Something the viewer can do now.
public enum SessionAction: Hashable, Sendable, Codable {
    case submit
    case interrupt(TurnID)
    case decide(RequestID, revision: UInt64)

    fileprivate enum Keys: String, CodingKey { case kind, turn, request, revision }

    public init(from decoder: any Decoder) throws {
        let body = try decoder.container(keyedBy: Keys.self)
        switch try body.decode(String.self, forKey: .kind) {
        case "submit": self = .submit
        case "interrupt": self = .interrupt(try body.decode(TurnID.self, forKey: .turn))
        case "decide":
            self = .decide(
                try body.decode(RequestID.self, forKey: .request),
                revision: try body.decode(UInt64.self, forKey: .revision))
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .kind, in: body, debugDescription: "unknown action")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var body = encoder.container(keyedBy: Keys.self)
        switch self {
        case .submit: try body.encode("submit", forKey: .kind)
        case .interrupt(let turn):
            try body.encode("interrupt", forKey: .kind)
            try body.encode(turn, forKey: .turn)
        case .decide(let request, let revision):
            try body.encode("decide", forKey: .kind)
            try body.encode(request, forKey: .request)
            try body.encode(revision, forKey: .revision)
        }
    }
}

public struct BlockedAction: Equatable, Sendable, Encodable {
    public var action: SessionAction
    public var reason: Reason

    private enum Keys: String, CodingKey { case reason }

    public func encode(to encoder: any Encoder) throws {
        try action.encode(to: encoder)
        var body = encoder.container(keyedBy: Keys.self)
        try body.encode(reason, forKey: .reason)
    }
}

public struct Controls: Equatable, Sendable {
    public var actions: [SessionAction] = []
    public var blocked: [BlockedAction] = []

    public init() {}
}
