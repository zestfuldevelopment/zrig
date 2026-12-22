/// A request to change a session. It does not name its actor: the host takes that
/// from the connection. A retry sends the same command with the same ID.
public struct Command: Hashable, Sendable, Codable {
    public var schema: UInt32
    public var session: SessionID
    /// The incarnation shown when the person acted. A retry keeps it.
    public var incarnation: IncarnationID
    /// The sender's fence in the state that the person acted on. A retry keeps it.
    public var fence: EventID
    public var id: CommandID
    public var body: CommandBody

    public init(
        session: SessionID, incarnation: IncarnationID, fence: EventID, id: CommandID, body: CommandBody
    ) {
        schema = 0
        self.session = session
        self.incarnation = incarnation
        self.fence = fence
        self.id = id
        self.body = body
    }

    private enum Keys: String, CodingKey { case schema, session, incarnation, fence, id, kind, body }

    public init(from decoder: any Decoder) throws {
        let command = try decoder.container(keyedBy: Keys.self)
        schema = try command.decode(UInt32.self, forKey: .schema)
        session = try command.decode(SessionID.self, forKey: .session)
        incarnation = try command.decode(IncarnationID.self, forKey: .incarnation)
        fence = try command.decode(EventID.self, forKey: .fence)
        id = try command.decode(CommandID.self, forKey: .id)
        switch try command.decode(String.self, forKey: .kind) {
        case "submit": body = .submit(try command.decode(Submit.self, forKey: .body))
        case "decide": body = .decide(try command.decode(Decide.self, forKey: .body))
        case "interrupt": body = .interrupt(try command.decode(Interrupt.self, forKey: .body))
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .kind, in: command, debugDescription: "unknown command")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var command = encoder.container(keyedBy: Keys.self)
        try command.encode(schema, forKey: .schema)
        try command.encode(session, forKey: .session)
        try command.encode(incarnation, forKey: .incarnation)
        try command.encode(fence, forKey: .fence)
        try command.encode(id, forKey: .id)
        switch body {
        case .submit(let submit):
            try command.encode("submit", forKey: .kind)
            try command.encode(submit, forKey: .body)
        case .decide(let decide):
            try command.encode("decide", forKey: .kind)
            try command.encode(decide, forKey: .body)
        case .interrupt(let interrupt):
            try command.encode("interrupt", forKey: .kind)
            try command.encode(interrupt, forKey: .body)
        }
    }
}

public enum CommandBody: Hashable, Sendable {
    case submit(Submit)
    case decide(Decide)
    case interrupt(Interrupt)
}

public struct Submit: Hashable, Sendable, Codable {
    public var text: WireString
    public init(text: WireString) { self.text = text }
}

public struct Decide: Hashable, Sendable, Codable {
    public var request: RequestID
    public var revision: UInt64
    /// The digest of the request as it was shown.
    public var digest: WireString
    public var answer: Answer

    public init(request: RequestID, revision: UInt64, digest: WireString, answer: Answer) {
        self.request = request
        self.revision = revision
        self.digest = digest
        self.answer = answer
    }
}

public struct Interrupt: Hashable, Sendable, Codable {
    public var turn: TurnID
    public init(turn: TurnID) { self.turn = turn }
}

/// How the host answered a command.
public enum Outcome: Hashable, Sendable, Codable {
    case accepted
    /// Evaluated and turned down. Recorded.
    case rejected(Reason)
    /// Not evaluated, so it has no effect now. After `fenced` or
    /// `wrong_incarnation`, an earlier copy may have had one.
    case refused(Reason)

    private enum Keys: String, CodingKey { case status, reason }

    public init(from decoder: any Decoder) throws {
        let body = try decoder.container(keyedBy: Keys.self)
        switch try body.decode(String.self, forKey: .status) {
        case "accepted": self = .accepted
        case "rejected": self = .rejected(try body.decode(Reason.self, forKey: .reason))
        case "refused": self = .refused(try body.decode(Reason.self, forKey: .reason))
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .status, in: body, debugDescription: "unknown outcome")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var body = encoder.container(keyedBy: Keys.self)
        switch self {
        case .accepted: try body.encode("accepted", forKey: .status)
        case .rejected(let reason):
            try body.encode("rejected", forKey: .status)
            try body.encode(reason, forKey: .reason)
        case .refused(let reason):
            try body.encode("refused", forKey: .status)
            try body.encode(reason, forKey: .reason)
        }
    }
}
