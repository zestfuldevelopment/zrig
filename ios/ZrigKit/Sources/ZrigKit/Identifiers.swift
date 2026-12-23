/// An opaque ID: 1 to 64 characters from `A-Z a-z 0-9 _ -`. Compare it, never
/// parse it. The tag keeps one kind of ID from standing in for another.
public struct ID<Tag>: Hashable, Sendable, Codable, CustomStringConvertible {
    public let text: String

    public init?(_ text: String) {
        let allowed = text.utf8.allSatisfy { byte in
            switch byte {
            case UInt8(ascii: "a")...UInt8(ascii: "z"), UInt8(ascii: "A")...UInt8(ascii: "Z"),
                UInt8(ascii: "0")...UInt8(ascii: "9"), UInt8(ascii: "_"), UInt8(ascii: "-"):
                true
            default: false
            }
        }
        guard allowed, (1...64).contains(text.utf8.count) else { return nil }
        self.text = text
    }

    public var description: String { text }

    public init(from decoder: any Decoder) throws {
        let value = try decoder.singleValueContainer()
        guard let id = ID(try value.decode(String.self)) else {
            throw DecodingError.dataCorruptedError(in: value, debugDescription: "not a valid ID")
        }
        self = id
    }

    public func encode(to encoder: any Encoder) throws {
        var value = encoder.singleValueContainer()
        try value.encode(text)
    }
}

public enum SessionTag {}
public enum IncarnationTag {}
public enum EventTag {}
public enum ActorTag {}
public enum CommandTag {}
public enum DispatchTag {}
public enum TurnTag {}
public enum ItemTag {}
public enum RequestTag {}
public enum OptionTag {}

public typealias SessionID = ID<SessionTag>
public typealias IncarnationID = ID<IncarnationTag>
public typealias EventID = ID<EventTag>
public typealias ActorID = ID<ActorTag>
public typealias CommandID = ID<CommandTag>
public typealias DispatchID = ID<DispatchTag>
public typealias TurnID = ID<TurnTag>
public typealias ItemID = ID<ItemTag>
public typealias RequestID = ID<RequestTag>
public typealias OptionID = ID<OptionTag>
