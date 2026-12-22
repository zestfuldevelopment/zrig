/// What the host sends. A client ignores a kind it does not know.
public enum HostFrame: Sendable, Equatable, Decodable {
    case welcome(Welcome)
    case attached(Attached)
    case snapshot(Snapshot)
    case event(Event)
    case result(CommandResult)
    case closed(Closed)
    case other(String)

    private enum Keys: String, CodingKey { case kind, body }

    public init(from decoder: any Decoder) throws {
        let frame = try decoder.container(keyedBy: Keys.self)
        let kind = try frame.decode(String.self, forKey: .kind)
        switch kind {
        case "welcome": self = .welcome(try frame.decode(Welcome.self, forKey: .body))
        case "attached": self = .attached(try frame.decode(Attached.self, forKey: .body))
        case "snapshot": self = .snapshot(try frame.decode(Snapshot.self, forKey: .body))
        case "event": self = .event(try frame.decode(Event.self, forKey: .body))
        case "result": self = .result(try frame.decode(CommandResult.self, forKey: .body))
        case "closed": self = .closed(try frame.decode(Closed.self, forKey: .body))
        default: self = .other(kind)
        }
    }
}

/// What a client sends.
public enum ClientFrame: Sendable, Equatable, Encodable {
    case hello(Hello)
    case attach(Attach)
    case detach(SessionID)
    case command(Command)

    private enum Keys: String, CodingKey { case kind, body }
    private struct Detach: Encodable { var session: SessionID }

    public func encode(to encoder: any Encoder) throws {
        var frame = encoder.container(keyedBy: Keys.self)
        switch self {
        case .hello(let hello):
            try frame.encode("hello", forKey: .kind)
            try frame.encode(hello, forKey: .body)
        case .attach(let attach):
            try frame.encode("attach", forKey: .kind)
            try frame.encode(attach, forKey: .body)
        case .detach(let session):
            try frame.encode("detach", forKey: .kind)
            try frame.encode(Detach(session: session), forKey: .body)
        case .command(let command):
            try frame.encode("command", forKey: .kind)
            try frame.encode(command, forKey: .body)
        }
    }
}

public struct Hello: Sendable, Equatable, Encodable {
    public var schemas: [UInt32]
    public var client: String
    public var credential: String?

    public init(schemas: [UInt32] = [0], client: String, credential: String? = nil) {
        self.schemas = schemas
        self.client = client
        self.credential = credential
    }
}

public struct Welcome: Sendable, Equatable, Decodable {
    public var schema: UInt32
    public var actor: ActorID
}

public struct Position: Sendable, Equatable, Encodable {
    public var cursor: Cursor
    public var event: EventID
}

public struct Attach: Sendable, Equatable, Encodable {
    public var session: SessionID
    public var after: Position?
}

public enum Next: String, Sendable, Decodable { case events, snapshot, diverged }

public struct Attached: Sendable, Equatable, Decodable {
    public var session: SessionID
    public var incarnation: IncarnationID
    public var head: UInt64
    public var next: Next
}

public struct Snapshot: Sendable, Equatable, Decodable {
    public var schema: UInt32
    public var session: SessionID
    public var cursor: Cursor
    public var event: EventID?
    public var state: SessionState
}

public struct CommandResult: Sendable, Equatable, Decodable {
    public var session: SessionID
    public var command: CommandID
    public var outcome: Outcome
    public var sequence: UInt64?

    private enum Keys: String, CodingKey { case session, command, sequence }

    public init(from decoder: any Decoder) throws {
        let body = try decoder.container(keyedBy: Keys.self)
        session = try body.decode(SessionID.self, forKey: .session)
        command = try body.decode(CommandID.self, forKey: .command)
        sequence = try body.decodeIfPresent(UInt64.self, forKey: .sequence)
        outcome = try Outcome(from: decoder)
    }
}

public struct Closed: Sendable, Equatable, Decodable {
    public var reason: CloseReason
}
