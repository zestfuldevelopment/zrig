/// One committed fact about a session. The whole object is kept, so an event of
/// any kind can be written again unchanged (RIG-EVT-003).
public struct Event: Sendable, Equatable, Codable {
    public let schema: UInt32
    public let session: SessionID
    public let cursor: Cursor
    public let id: EventID
    /// Host clock in milliseconds. For display only; it never decides order.
    public let at: UInt64
    public let kind: String
    /// Whether a reader that cannot apply this may go on offering actions.
    public let skippable: Bool
    public let body: JSONValue
    private let members: [String: JSONValue]

    private static let known: Set = [
        "schema", "session", "cursor", "id", "at", "kind", "skippable", "body",
    ]

    public init(from decoder: any Decoder) throws {
        let value = try decoder.singleValueContainer()
        let members = try value.decode([String: JSONValue].self)
        func member<T: Decodable>(_ name: String) throws -> T {
            guard let member = members[name] else {
                throw DecodingError.dataCorruptedError(
                    in: value, debugDescription: "event has no \(name)")
            }
            return try member.decode(T.self)
        }
        schema = try member("schema")
        session = try member("session")
        cursor = try member("cursor")
        id = try member("id")
        at = try member("at")
        kind = try member("kind")
        skippable = try members["skippable"]?.decode(Bool.self) ?? false
        guard let body = members["body"] else {
            throw DecodingError.dataCorruptedError(in: value, debugDescription: "event has no body")
        }
        self.body = body
        self.members = members
    }

    public func encode(to encoder: any Encoder) throws {
        var value = encoder.singleValueContainer()
        try value.encode(members)
    }

    /// The same event, unknown members included. Bodies are compared as JSON
    /// values; the Rust core compares their bytes.
    public static func == (a: Event, b: Event) -> Bool {
        a.schema == b.schema && a.session == b.session && a.cursor == b.cursor && a.id == b.id
            && a.at == b.at && a.kind == b.kind && a.skippable == b.skippable && a.body == b.body
            && a.members.filter { !known.contains($0.key) } == b.members.filter { !known.contains($0.key) }
    }
}
