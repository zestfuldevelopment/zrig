import CryptoKit
import Foundation

/// Device authentication that runs before the session protocol, as agreed with
/// the host owner. The key never crosses the socket. Both proofs cover the port,
/// so an exchange relayed from another port does not verify.
public struct Handshake: Sendable {
    public var deviceID: String
    public var clientNonce: Data
    public var hostNonce: Data
    public var port: UInt16

    public init(deviceID: String, clientNonce: Data, hostNonce: Data, port: UInt16) {
        self.deviceID = deviceID
        self.clientNonce = clientNonce
        self.hostNonce = hostNonce
        self.port = port
    }

    /// Check this before believing anything else the peer says.
    public func verifies(hostProof: Data, key: SymmetricKey) -> Bool {
        HMAC<SHA256>.isValidAuthenticationCode(
            hostProof, authenticating: message("zrig-host-v0"), using: key)
    }

    public func clientProof(key: SymmetricKey) -> Data {
        Data(HMAC<SHA256>.authenticationCode(for: message("zrig-client-v0"), using: key))
    }

    private func message(_ label: String) -> Data {
        var message = Data(label.utf8)
        message.append(0)
        message.append(contentsOf: deviceID.utf8)
        message.append(0)
        message.append(clientNonce)
        message.append(hostNonce)
        message.append(UInt8(port >> 8))
        message.append(UInt8(port & 0xff))
        return message
    }
}

extension Data {
    /// Nil unless the text is an even number of hex digits.
    public init?(hex: String) {
        let digits = hex.utf8.map { Character(UnicodeScalar($0)).hexDigitValue }
        guard digits.count.isMultiple(of: 2), !digits.contains(nil) else { return nil }
        self = Data(
            stride(from: 0, to: digits.count, by: 2).map { UInt8(digits[$0]! << 4 | digits[$0 + 1]!) })
    }

    public var hex: String { map { String(format: "%02x", $0) }.joined() }
}
