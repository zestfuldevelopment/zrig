import Foundation

/// The contract's JSON, read strictly. Foundation's decoder silently accepts
/// duplicate keys and large integers, so host bytes go through this instead.
/// Rejected: duplicate keys, member names that are not ASCII, `null`,
/// fractions, exponents, `-0`, integers beyond ±(2^53 − 1), arrays and objects
/// more than 64 deep, lone surrogates and anything after the value.
public struct StrictJSON {
    public struct Invalid: Error, Equatable, Sendable {
        public let reason: String
        public let offset: Int
    }

    private static let largest: Int64 = (1 << 53) - 1
    private static let depthLimit = 64

    private let bytes: [UInt8]
    private var index = 0

    public static func parse(_ data: Data) throws -> JSONValue {
        var parser = StrictJSON(bytes: [UInt8](data))
        guard String(bytes: parser.bytes, encoding: .utf8) != nil else { throw parser.fail("not UTF-8") }
        let value = try parser.value(depth: 0)
        parser.skipSpace()
        guard parser.index == parser.bytes.count else { throw parser.fail("trailing bytes") }
        return value
    }

    private func fail(_ reason: String) -> Invalid { Invalid(reason: reason, offset: index) }

    private mutating func skipSpace() {
        while index < bytes.count, [0x20, 0x09, 0x0a, 0x0d].contains(bytes[index]) { index += 1 }
    }

    private mutating func take(_ byte: Character) -> Bool {
        skipSpace()
        guard index < bytes.count, bytes[index] == byte.asciiValue else { return false }
        index += 1
        return true
    }

    private mutating func value(depth: Int) throws -> JSONValue {
        skipSpace()
        guard index < bytes.count else { throw fail("unexpected end") }
        switch bytes[index] {
        case UInt8(ascii: "{"), UInt8(ascii: "["):
            // `depth` counts the arrays and objects around this one.
            guard depth < Self.depthLimit else { throw fail("too deeply nested") }
            return bytes[index] == UInt8(ascii: "{") ? try object(depth: depth) : try array(depth: depth)
        case UInt8(ascii: "\""): return .string(try string())
        case UInt8(ascii: "t"): return try word("true", .bool(true))
        case UInt8(ascii: "f"): return try word("false", .bool(false))
        default: return try integer()
        }
    }

    private mutating func word(_ word: String, _ value: JSONValue) throws -> JSONValue {
        guard bytes[index...].starts(with: word.utf8) else { throw fail("unknown word") }
        index += word.utf8.count
        return value
    }

    private mutating func object(depth: Int) throws -> JSONValue {
        index += 1
        var object: [String: JSONValue] = [:]
        if take("}") { return .object(object) }
        repeat {
            skipSpace()
            guard index < bytes.count, bytes[index] == UInt8(ascii: "\"") else { throw fail("expected a key") }
            let key = try string()
            guard take(":") else { throw fail("expected a colon") }
            // Names are ASCII on both sides, so no two of them can be spellings that
            // Swift would treat as one and Rust as two.
            guard key.utf8.allSatisfy({ $0 < 0x80 }) else { throw fail("member name is not ASCII") }
            guard object[key] == nil else { throw fail("duplicate key") }
            object[key] = try value(depth: depth + 1)
        } while take(",")
        guard take("}") else { throw fail("expected the end of an object") }
        return .object(object)
    }

    private mutating func array(depth: Int) throws -> JSONValue {
        index += 1
        var array: [JSONValue] = []
        if take("]") { return .array(array) }
        repeat {
            array.append(try value(depth: depth + 1))
        } while take(",")
        guard take("]") else { throw fail("expected the end of an array") }
        return .array(array)
    }

    private mutating func integer() throws -> JSONValue {
        let start = index
        if bytes[index] == UInt8(ascii: "-") { index += 1 }
        let digits = index
        while index < bytes.count, (UInt8(ascii: "0")...UInt8(ascii: "9")).contains(bytes[index]) { index += 1 }
        guard index > digits else { throw fail("expected a value") }
        guard bytes[digits] != UInt8(ascii: "0") || index == digits + 1 else { throw fail("leading zero") }
        if index < bytes.count, [UInt8(ascii: "."), UInt8(ascii: "e"), UInt8(ascii: "E")].contains(bytes[index]) {
            throw fail("not an integer")
        }
        guard let number = Int64(String(decoding: bytes[start..<index], as: UTF8.self)),
            (-Self.largest...Self.largest).contains(number)
        else { throw fail("integer out of range") }
        guard number != 0 || bytes[start] != UInt8(ascii: "-") else { throw fail("negative zero") }
        return .integer(number)
    }

    private mutating func string() throws -> String {
        index += 1
        var text: [UInt8] = []
        while index < bytes.count {
            let byte = bytes[index]
            index += 1
            switch byte {
            case UInt8(ascii: "\""): return String(decoding: text, as: UTF8.self)
            case 0..<0x20: throw fail("control character in a string")
            case UInt8(ascii: "\\"):
                guard index < bytes.count else { break }
                let escape = bytes[index]
                index += 1
                switch escape {
                case UInt8(ascii: "\""), UInt8(ascii: "\\"), UInt8(ascii: "/"): text.append(escape)
                case UInt8(ascii: "b"): text.append(0x08)
                case UInt8(ascii: "f"): text.append(0x0c)
                case UInt8(ascii: "n"): text.append(0x0a)
                case UInt8(ascii: "r"): text.append(0x0d)
                case UInt8(ascii: "t"): text.append(0x09)
                case UInt8(ascii: "u"): text.append(contentsOf: String(try scalar()).utf8)
                default: throw fail("unknown escape")
                }
            default: text.append(byte)
            }
        }
        throw fail("unterminated string")
    }

    private mutating func hexUnit() throws -> UInt32 {
        guard index + 4 <= bytes.count,
            bytes[index..<index + 4].allSatisfy({ Character(UnicodeScalar($0)).isHexDigit }),
            let unit = UInt32(String(decoding: bytes[index..<index + 4], as: UTF8.self), radix: 16)
        else { throw fail("bad unicode escape") }
        index += 4
        return unit
    }

    private mutating func scalar() throws -> Unicode.Scalar {
        var unit = try hexUnit()
        if (0xD800..<0xDC00).contains(unit) {
            guard bytes[index...].starts(with: "\\u".utf8) else { throw fail("lone surrogate") }
            index += 2
            let low = try hexUnit()
            guard (0xDC00..<0xE000).contains(low) else { throw fail("lone surrogate") }
            unit = 0x10000 + ((unit - 0xD800) << 10) + (low - 0xDC00)
        }
        guard let scalar = Unicode.Scalar(unit) else { throw fail("lone surrogate") }
        return scalar
    }
}
