import Foundation

/// The host transport's frame: a 4-byte big-endian length, then that many bytes
/// of UTF-8 JSON. This handles bytes only; what a frame means is the contract's.
public enum FrameError: Error, Equatable, Sendable {
    case empty
    case tooLarge(length: Int, limit: Int)
}

public enum FrameLimit {
    public static let beforeAuthentication = 4 * 1024
    public static let fromHost = 16 * 1024 * 1024
    public static let toHost = 1024 * 1024
}

public func encodeFrame(_ payload: Data, limit: Int) throws(FrameError) -> Data {
    if payload.isEmpty { throw .empty }
    if payload.count > limit { throw .tooLarge(length: payload.count, limit: limit) }
    var frame = withUnsafeBytes(of: UInt32(payload.count).bigEndian) { Data($0) }
    frame.append(payload)
    return frame
}

/// Takes bytes as they arrive and gives back one frame at a time, so the limit
/// can be raised between frames once the host is authenticated. A bad length
/// ends the stream: the connection must be closed, never resynchronised.
public struct FrameDecoder: Sendable {
    public var limit: Int
    private var buffer = Data()
    private var failure: FrameError?

    public init(limit: Int = FrameLimit.beforeAuthentication) {
        self.limit = limit
    }

    public mutating func append(_ bytes: Data) {
        if failure == nil { buffer.append(bytes) }
    }

    /// Nil until a whole frame has arrived.
    public mutating func next() throws(FrameError) -> Data? {
        if let failure { throw failure }
        guard buffer.count >= 4 else { return nil }
        let length = buffer.prefix(4).reduce(0) { $0 << 8 | Int($1) }
        // Checked from the header alone, before waiting for or keeping a body.
        if length == 0 { throw fail(.empty) }
        if length > limit { throw fail(.tooLarge(length: length, limit: limit)) }
        guard buffer.count >= 4 + length else { return nil }
        let payload = Data(buffer.dropFirst(4).prefix(length))
        buffer = Data(buffer.dropFirst(4 + length))
        return payload
    }

    private mutating func fail(_ error: FrameError) -> FrameError {
        failure = error
        buffer = Data()
        return error
    }
}
