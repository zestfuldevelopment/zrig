import Foundation

/// What the host sends. A client ignores a kind it does not know.
public enum HostFrame: Sendable, Equatable {
    case welcome(Welcome)
    case attached(Attached)
    case snapshot(Snapshot)
    case event(Event)
    case result(CommandResult)
    case ping(Ping)
    case pong(Ping)
    case closed(Closed)
    case other(String)

    public struct Malformed: Error, Equatable, Sendable {}

    /// The only way in from host bytes.
    public init(parsing data: Data) throws {
        try self.init(StrictJSON.parse(data))
    }

    public init(_ value: JSONValue) throws {
        guard case .string(let kind) = value["kind"], let body = value["body"] else { throw Malformed() }
        switch kind {
        case "welcome": self = .welcome(try body.decode(Welcome.self))
        case "attached": self = .attached(try body.decode(Attached.self))
        case "snapshot": self = .snapshot(try body.decode(Snapshot.self))
        case "event": self = .event(try Event(body))
        case "result": self = .result(try body.decode(CommandResult.self))
        case "ping": self = .ping(try body.decode(Ping.self))
        case "pong": self = .pong(try body.decode(Ping.self))
        case "closed": self = .closed(try body.decode(Closed.self))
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
    case ping(Ping)
    case pong(Ping)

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
        case .ping(let ping):
            try frame.encode("ping", forKey: .kind)
            try frame.encode(ping, forKey: .body)
        case .pong(let ping):
            try frame.encode("pong", forKey: .kind)
            try frame.encode(ping, forKey: .body)
        }
    }
}

/// It holds no credential: the transport knows who is on the connection before
/// the first frame.
public struct Hello: Sendable, Equatable, Encodable {
    public var schemas: [UInt32]
    public var client: String

    public init(schemas: [UInt32] = [0], client: String) {
        self.schemas = schemas
        self.client = client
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
    /// The answer repeats it, so an answer to an earlier attach cannot pass.
    public var attach: UInt64
    public var after: Position?
}

public struct Ping: Sendable, Equatable, Codable {
    public var n: UInt64

    public init(n: UInt64) {
        self.n = n
    }
}

public enum Next: String, Sendable, Decodable { case events, snapshot, diverged }

public struct Attached: Sendable, Equatable, Decodable {
    public var session: SessionID
    public var attach: UInt64
    public var incarnation: IncarnationID
    public var head: UInt64
    public var next: Next
}

public struct Snapshot: Sendable, Equatable, Decodable {
    public var schema: UInt32
    public var session: SessionID
    public var attach: UInt64
    public var cursor: Cursor
    /// The event at `cursor`.
    public var event: EventID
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

    public init(reason: CloseReason) {
        self.reason = reason
    }
}
