/// One committed fact about a session. The whole object is kept, so an event of
/// any kind can be written again unchanged (RIG-EVT-003).
public struct Event: Sendable, Equatable, Encodable {
    public let schema: UInt32
    public let session: SessionID
    public let cursor: Cursor
    public let id: EventID
    /// Host clock in milliseconds. For display only; it never decides order.
    public let at: UInt64
    public let kind: String
    /// Whether a reader that cannot apply this may go on offering actions.
    public let skippable: Bool
    /// Whether this is the last event of its commit. A client shows nothing of a
    /// commit before it has this event.
    public let endsCommit: Bool
    public let body: JSONValue
    /// The whole event, unknown members included, with both defaults written out.
    private let members: [String: JSONValue]

    public init(_ value: JSONValue) throws {
        struct Missing: Error { var member: String }
        guard case .object(var members) = value else { throw Missing(member: "object") }
        func member<T: Decodable>(_ name: String) throws -> T {
            guard let member = members[name] else { throw Missing(member: name) }
            return try member.decode(T.self)
        }
        schema = try member("schema")
        session = try member("session")
        cursor = try member("cursor")
        id = try member("id")
        at = try member("at")
        kind = try member("kind")
        skippable = try members["skippable"]?.decode(Bool.self) ?? false
        endsCommit = try members["ends_commit"]?.decode(Bool.self) ?? false
        guard let body = members["body"] else { throw Missing(member: "body") }
        self.body = body
        members["skippable"] = .bool(skippable)
        members["ends_commit"] = .bool(endsCommit)
        self.members = members
    }

    public func encode(to encoder: any Encoder) throws {
        var value = encoder.singleValueContainer()
        try value.encode(members)
    }

    /// Equal values, unknown members included, at every depth. Strings are
    /// compared by their bytes.
    public static func == (a: Event, b: Event) -> Bool {
        a.members == b.members
    }
}
