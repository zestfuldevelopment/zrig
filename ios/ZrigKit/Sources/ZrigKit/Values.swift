// Session protocol v0 values. These follow crates/zrig-proto, which is a draft.
// Names differ from Rust only where Swift or SwiftUI already uses the word.

/// A string with known values. One this version does not know is kept as it is.
public protocol OpenValue: RawRepresentable, Hashable, Sendable, Codable where RawValue == String {}

extension OpenValue {
    public static func == (a: Self, b: Self) -> Bool { a.rawValue.utf8.elementsEqual(b.rawValue.utf8) }
}

public struct ItemKind: OpenValue {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }
    public static let userMessage = Self(rawValue: "user_message")
    public static let agentMessage = Self(rawValue: "agent_message")
    public static let reasoning = Self(rawValue: "reasoning")
    public static let tool = Self(rawValue: "tool")
    public static let notice = Self(rawValue: "notice")
    /// The provider says that a limit of the account is reached. Work may still go on, and
    /// nobody says when the limit is over.
    public static let limit = Self(rawValue: "limit")
}

/// What a turn has used so far, as far as the provider says so. A number that is nil was
/// not reported. That is not zero, and 0 is a measured zero.
public struct Usage: Hashable, Sendable, Codable {
    /// All input, with what came from a cache.
    public var inputTokens: UInt64?
    /// The part of `inputTokens` that came from a cache.
    public var cachedInputTokens: UInt64?
    /// All output, with the reasoning.
    public var outputTokens: UInt64?
    /// The provider's own estimate, in millionths of a US dollar. It is not a bill, and a
    /// view says so.
    public var estimatedCostUSDMicros: UInt64?
    /// Something is or may be missing from the numbers.
    public var partial = false

    private enum CodingKeys: String, CodingKey {
        case partial
        case inputTokens = "input_tokens"
        case cachedInputTokens = "cached_input_tokens"
        case outputTokens = "output_tokens"
        case estimatedCostUSDMicros = "estimated_cost_usd_micros"
    }

    public init(from decoder: any Decoder) throws {
        let body = try decoder.container(keyedBy: CodingKeys.self)
        inputTokens = try body.decodeIfPresent(UInt64.self, forKey: .inputTokens)
        cachedInputTokens = try body.decodeIfPresent(UInt64.self, forKey: .cachedInputTokens)
        outputTokens = try body.decodeIfPresent(UInt64.self, forKey: .outputTokens)
        estimatedCostUSDMicros = try body.decodeIfPresent(UInt64.self, forKey: .estimatedCostUSDMicros)
        partial = try body.decodeIfPresent(Bool.self, forKey: .partial) ?? false
    }

    /// `partial` is left out unless it is true, so that two equal values are written alike.
    public func encode(to encoder: any Encoder) throws {
        var body = encoder.container(keyedBy: CodingKeys.self)
        try body.encodeIfPresent(inputTokens, forKey: .inputTokens)
        try body.encodeIfPresent(cachedInputTokens, forKey: .cachedInputTokens)
        try body.encodeIfPresent(outputTokens, forKey: .outputTokens)
        try body.encodeIfPresent(estimatedCostUSDMicros, forKey: .estimatedCostUSDMicros)
        if partial { try body.encode(true, forKey: .partial) }
    }
}

public struct Support: OpenValue {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }
    public static let supported = Self(rawValue: "supported")
    public static let unsupported = Self(rawValue: "unsupported")
    public static let unknown = Self(rawValue: "unknown")
}

public struct WithdrawReason: OpenValue {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }
    /// The host refused it itself, as widening access or possibly so.
    public static let expandsAccess = Self(rawValue: "expands_access")
    public static let notAnswerable = Self(rawValue: "not_answerable")
    public static let turnEnded = Self(rawValue: "turn_ended")
    public static let interrupted = Self(rawValue: "interrupted")
    public static let provider = Self(rawValue: "provider")
    public static let runEnded = Self(rawValue: "run_ended")
}

/// What the host told the provider about asking, when the run started. It does not say what
/// the provider then does: the user's own rules may let something run unasked. A view shows
/// a value that it does not know as not known, and never as one of these.
public struct RunMode: OpenValue {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }
    /// To ask before it changes files.
    public static let edits = Self(rawValue: "edits")
    /// The same, but its commands run without asking, in a sandbox that cannot write and has no
    /// network. So it reads by itself, also outside the project.
    public static let readsAndEdits = Self(rawValue: "reads_and_edits")
    /// To change files and run commands in its sandbox without asking.
    public static let sandbox = Self(rawValue: "sandbox")
}

/// Whether the provider confines what its tools can reach.
public struct Sandbox: OpenValue {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }
    public static let active = Self(rawValue: "active")
    /// Whatever is allowed runs with the user's own access.
    public static let inactive = Self(rawValue: "inactive")
}

/// The provider behind a run, and where its support was tested.
public struct RunProvider: Equatable, Sendable, Codable {
    public struct Tested: Equatable, Sendable, Codable {
        public var version: WireString
        public var host: WireString
    }

    public var version: WireString?
    public var host: WireString
    public var tested: [Tested]

    /// Evidence from one host does not count for another.
    public var isTested: Bool {
        tested.contains { $0.version == version && $0.host == host }
    }
}

public struct RunEnd: OpenValue {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }
}

public struct CommandKind: OpenValue {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }
    public static let submit = Self(rawValue: "submit")
    public static let decide = Self(rawValue: "decide")
    public static let interrupt = Self(rawValue: "interrupt")
}

/// Why a command was turned down or an action is blocked.
public struct Reason: OpenValue {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }
    public static let notAdmitted = Self(rawValue: "not_admitted")
    public static let notPermitted = Self(rawValue: "not_permitted")
    public static let unsupportedEvent = Self(rawValue: "unsupported_event")
    public static let notReady = Self(rawValue: "not_ready")
    public static let busy = Self(rawValue: "busy")
    public static let unsupported = Self(rawValue: "unsupported")
    public static let unknownTurn = Self(rawValue: "unknown_turn")
    public static let turnEnded = Self(rawValue: "turn_ended")
    public static let alreadyRequested = Self(rawValue: "already_requested")
    public static let unknownRequest = Self(rawValue: "unknown_request")
    public static let alreadyDecided = Self(rawValue: "already_decided")
    public static let withdrawn = Self(rawValue: "withdrawn")
    public static let staleRevision = Self(rawValue: "stale_revision")
    public static let notAnswerable = Self(rawValue: "not_answerable")
    public static let expandsAccess = Self(rawValue: "expands_access")
    public static let interrupted = Self(rawValue: "interrupted")
    public static let unknownCommand = Self(rawValue: "unknown_command")
    /// Made before the host found out that the log had lost events.
    public static let fenced = Self(rawValue: "fenced")
    public static let wrongIncarnation = Self(rawValue: "wrong_incarnation")
    /// The host is newer, and the request has something that this version does not
    /// know. Nobody agrees to what they were not shown.
    public static let unsupportedRequest = Self(rawValue: "unsupported_request")
    public static let catchingUp = Self(rawValue: "catching_up")
    public static let gap = Self(rawValue: "gap")
    public static let resync = Self(rawValue: "resync")
    public static let closed = Self(rawValue: "closed")
}

public struct CloseReason: OpenValue {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }
    public static let revoked = Self(rawValue: "revoked")
    public static let unauthorized = Self(rawValue: "unauthorized")
    public static let unsupportedSchema = Self(rawValue: "unsupported_schema")
    public static let protocolError = Self(rawValue: "protocol_error")
    public static let tooSlow = Self(rawValue: "too_slow")
    public static let hostStopping = Self(rawValue: "host_stopping")
    public static let disconnected = Self(rawValue: "disconnected")

    /// The client stays away until a person asks it to connect again. That
    /// includes a reason it does not know, which may be about its access.
    public var isFinal: Bool {
        ![.protocolError, .tooSlow, .hostStopping, .disconnected].contains(self)
    }
}

/// A position in one session's log. The first event has sequence 1.
public struct Cursor: Hashable, Sendable, Codable {
    public var incarnation: IncarnationID
    public var sequence: UInt64

    public init(incarnation: IncarnationID, sequence: UInt64) {
        self.incarnation = incarnation
        self.sequence = sequence
    }
}

/// Exactly what a tool does or asks to do. All text is provider data.
public enum ToolOperation: Hashable, Sendable, Codable {
    case command(command: WireString, directory: WireString?)
    case fileChange([FileChange])
    case tool(name: WireString, input: WireString)

    private enum Keys: String, CodingKey { case kind, command, directory, changes, name, input }

    public init(from decoder: any Decoder) throws {
        let body = try decoder.container(keyedBy: Keys.self)
        switch try body.decode(String.self, forKey: .kind) {
        case "command":
            self = .command(
                command: try body.decode(WireString.self, forKey: .command),
                directory: try body.decodeIfPresent(WireString.self, forKey: .directory))
        case "file_change":
            self = .fileChange(try body.decode([FileChange].self, forKey: .changes))
        case "tool":
            self = .tool(
                name: try body.decode(WireString.self, forKey: .name),
                input: try body.decode(WireString.self, forKey: .input))
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .kind, in: body, debugDescription: "unknown operation")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var body = encoder.container(keyedBy: Keys.self)
        switch self {
        case .command(let command, let directory):
            try body.encode("command", forKey: .kind)
            try body.encode(command, forKey: .command)
            try body.encodeIfPresent(directory, forKey: .directory)
        case .fileChange(let changes):
            try body.encode("file_change", forKey: .kind)
            try body.encode(changes, forKey: .changes)
        case .tool(let name, let input):
            try body.encode("tool", forKey: .kind)
            try body.encode(name, forKey: .name)
            try body.encode(input, forKey: .input)
        }
    }
}

public struct FileChange: Hashable, Sendable, Codable {
    public var path: WireString
    /// Where the change also moves the file to.
    public var movedTo: WireString?
    public var change: WireString
    public var diff: WireString

    private enum CodingKeys: String, CodingKey {
        case path, change, diff
        case movedTo = "moved_to"
    }
}

public enum ApprovalEffect: String, Sendable, Codable { case allow, deny }

/// How long an answer holds.
public enum ApprovalScope: String, Sendable, Codable { case once, session, persistent }

public struct ApprovalOption: Hashable, Sendable, Codable, Identifiable {
    public var id: OptionID
    public var label: WireString
    public var effect: ApprovalEffect
    public var scope: ApprovalScope
    public var endsTurn: Bool

    private enum CodingKeys: String, CodingKey {
        case id, label, effect, scope
        case endsTurn = "ends_turn"
    }
}

public struct Question: Hashable, Sendable, Codable, Identifiable {
    public var id: WireString
    public var prompt: WireString
    public var options: [WireString]
    public var freeText: Bool
    public var multiple: Bool
    public var secret: Bool

    private enum CodingKeys: String, CodingKey {
        case id, prompt, options, multiple, secret
        case freeText = "free_text"
    }
}

/// Whether allowing an operation gives the provider more access than the run
/// leaves it. None of the other values says that the operation is harmless.
public struct Access: OpenValue {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }
    public static let expands = Self(rawValue: "expands")
    /// The run has no sandbox, so there is no limit to expand.
    public static let noSandbox = Self(rawValue: "no_sandbox")
    public static let noMarker = Self(rawValue: "no_marker")
    /// The tool never runs in the sandbox, so the sandbox does not limit it.
    public static let neverSandboxed = Self(rawValue: "never_sandboxed")
    public static let probedCase = Self(rawValue: "probed_case")

    /// Whether this gives a reason why nothing is added. A value that this
    /// version does not know gives none.
    public var isWithin: Bool {
        [.noSandbox, .noMarker, .neverSandboxed, .probedCase].contains(self)
    }

    /// Whether a newer host says something here that this version cannot judge.
    public var isNew: Bool { !isWithin && self != .expands }
}

/// Who decides what the provider would ask about.
public struct Approver: OpenValue {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }
    public static let user = Self(rawValue: "user")
    /// A mode or an agent of the provider may approve in the user's place.
    public static let provider = Self(rawValue: "provider")
}

public struct Approval: Hashable, Sendable {
    public var operation: ToolOperation
    public var reason: WireString?
    /// Nil when the adapter does not know. Then nobody can allow it.
    public var access: Access?
    public var options: [ApprovalOption]

    /// The options a person may choose while the request can be decided, as
    /// `offered` in zrig-core has them. Nothing that widens access, or might,
    /// can be allowed, nor a grant that outlives the session.
    public func offers(_ option: ApprovalOption) -> Bool {
        option.effect == .deny || (access?.isWithin == true && option.scope != .persistent)
    }
}

/// What a request asks a person.
public enum Ask: Hashable, Sendable, Codable {
    case approval(Approval)
    case question([Question])

    private enum Keys: String, CodingKey {
        case kind, operation, reason, access, options, questions
    }

    public init(from decoder: any Decoder) throws {
        let body = try decoder.container(keyedBy: Keys.self)
        switch try body.decode(String.self, forKey: .kind) {
        case "approval":
            self = .approval(
                Approval(
                    operation: try body.decode(ToolOperation.self, forKey: .operation),
                    reason: try body.decodeIfPresent(WireString.self, forKey: .reason),
                    access: try body.decodeIfPresent(Access.self, forKey: .access),
                    options: try body.decode([ApprovalOption].self, forKey: .options)))
        case "question":
            self = .question(try body.decode([Question].self, forKey: .questions))
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .kind, in: body, debugDescription: "unknown ask")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var body = encoder.container(keyedBy: Keys.self)
        switch self {
        case .approval(let approval):
            try body.encode("approval", forKey: .kind)
            try body.encode(approval.operation, forKey: .operation)
            try body.encodeIfPresent(approval.reason, forKey: .reason)
            try body.encodeIfPresent(approval.access, forKey: .access)
            try body.encode(approval.options, forKey: .options)
        case .question(let questions):
            try body.encode("question", forKey: .kind)
            try body.encode(questions, forKey: .questions)
        }
    }
}

public struct QuestionAnswer: Hashable, Sendable, Codable {
    public var question: WireString
    public var values: [WireString]

    public init(question: WireString, values: [WireString]) {
        self.question = question
        self.values = values
    }
}

public enum Answer: Hashable, Sendable, Codable {
    case option(OptionID)
    case answers([QuestionAnswer])

    private enum Keys: String, CodingKey { case kind, option, answers }

    public init(from decoder: any Decoder) throws {
        let body = try decoder.container(keyedBy: Keys.self)
        switch try body.decode(String.self, forKey: .kind) {
        case "option": self = .option(try body.decode(OptionID.self, forKey: .option))
        case "answers": self = .answers(try body.decode([QuestionAnswer].self, forKey: .answers))
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .kind, in: body, debugDescription: "unknown answer")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var body = encoder.container(keyedBy: Keys.self)
        switch self {
        case .option(let option):
            try body.encode("option", forKey: .kind)
            try body.encode(option, forKey: .option)
        case .answers(let answers):
            try body.encode("answers", forKey: .kind)
            try body.encode(answers, forKey: .answers)
        }
    }
}

/// How an item ended. Only the provider says so.
public struct ItemOutcome: OpenValue {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }
    public static let completed = Self(rawValue: "completed")
    /// It may have run, in part or in full.
    public static let failed = Self(rawValue: "failed")
    /// Something from outside stopped it before it was done. What it did stays done.
    public static let cancelled = Self(rawValue: "cancelled")
    public static let notRun = Self(rawValue: "not_run")
    /// It has ended, and nobody knows how.
    public static let ended = Self(rawValue: "ended")
    /// Nobody knows whether it has ended.
    public static let unresolved = Self(rawValue: "unresolved")

    /// Whether it may still be running. So it may with a value that this version
    /// does not know.
    public var mayStillRun: Bool {
        ![.completed, .failed, .cancelled, .notRun, .ended].contains(self)
    }
}

/// What stopped an item from outside, if the provider says so.
public struct StoppedBy: OpenValue {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }
    public static let person = Self(rawValue: "person")
    public static let timeLimit = Self(rawValue: "time_limit")
    public static let unknown = Self(rawValue: "unknown")
}

public enum TurnOutcome: String, Sendable, Codable { case completed, interrupted, failed, lost }
public enum RunStatus: String, Sendable, Codable { case starting, ready, ended }
public enum DispatchStatus: String, Sendable, Codable {
    /// `sent` means handed over with no receipt. `closed` means the provider
    /// closed the request after the answer was sent, not that it used it.
    case pending, sent, closed, acknowledged, refused, unresolved
}
public enum RequestStatus: String, Sendable, Codable { case pending, decided, withdrawn }
