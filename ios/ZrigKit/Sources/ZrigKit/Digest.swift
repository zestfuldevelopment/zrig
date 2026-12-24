import CryptoKit
import Foundation

extension SessionRequest {
    /// Whether this version knows all that is asked. A newer host may ask with members that
    /// were dropped here. Its digest covers them, so it is not the digest of what is left.
    public var isUnderstood: Bool { ask.digest == digest }
}

extension Ask {
    /// The host's digest, worked out from what was read here: `sha256:` and the hash of
    /// this as canonical JSON.
    public var digest: WireString? {
        (try? JSONValue(encoding: self)).map(\.digest)
    }
}

extension JSONValue {
    /// `sha256:` and the hash of the canonical JSON, RFC 8785.
    public var digest: WireString {
        var text: [UInt8] = []
        writeCanonical(to: &text)
        let hash = SHA256.hash(data: Data(text)).map { byte in
            (byte < 16 ? "0" : "") + String(byte, radix: 16)
        }
        return WireString("sha256:" + hash.joined())
    }

    /// Members are sorted and there is no white space. The names of this protocol are ASCII,
    /// so every order of characters is the same for them, and its numbers are integers.
    private func writeCanonical(to out: inout [UInt8]) {
        switch self {
        case .null: out += "null".utf8
        case .bool(let bool): out += (bool ? "true" : "false").utf8
        case .integer(let integer): out += String(integer).utf8
        case .number(let number): out += String(number).utf8
        case .string(let string): Self.write(string, to: &out)
        case .array(let values):
            out += "[".utf8
            for (index, value) in values.enumerated() {
                if index > 0 { out += ",".utf8 }
                value.writeCanonical(to: &out)
            }
            out += "]".utf8
        case .object(let members):
            out += "{".utf8
            for (index, member) in members.sorted(by: { $0.key < $1.key }).enumerated() {
                if index > 0 { out += ",".utf8 }
                Self.write(member.key, to: &out)
                out += ":".utf8
                member.value.writeCanonical(to: &out)
            }
            out += "}".utf8
        }
    }

    /// Only what JSON cannot have in a string is escaped, and each in one way.
    private static func write(_ string: String, to out: inout [UInt8]) {
        out += "\"".utf8
        for byte in string.utf8 {
            switch byte {
            case UInt8(ascii: "\""): out += "\\\"".utf8
            case UInt8(ascii: "\\"): out += "\\\\".utf8
            case 0x08: out += "\\b".utf8
            case 0x09: out += "\\t".utf8
            case 0x0a: out += "\\n".utf8
            case 0x0c: out += "\\f".utf8
            case 0x0d: out += "\\r".utf8
            case ..<0x20: out += ((byte < 16 ? "\\u000" : "\\u00") + String(byte, radix: 16)).utf8
            default: out.append(byte)
            }
        }
        out += "\"".utf8
    }
}
