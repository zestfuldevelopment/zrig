import CryptoKit
import Foundation
import Testing
import ZrigKit

// The inline case is copied from the host owner's vectors (synthetic key). The
// whole file is also checked once it is in the checkout.

private let vectors = sharedPath(
    "ZRIG_HANDSHAKE_VECTORS", "crates/zrig-client/fixtures/handshake-v0.json")

private struct Case: Decodable {
    struct Endpoint: Decodable { var port: UInt16? }
    var key, device_id, client_nonce, host_nonce, host_proof, client_proof: String
    var endpoint: Endpoint
}

private func check(_ vector: Case, port: UInt16) throws {
    let key = SymmetricKey(data: try #require(Data(hex: vector.key)))
    let handshake = Handshake(
        deviceID: vector.device_id,
        clientNonce: try #require(Data(hex: vector.client_nonce)),
        hostNonce: try #require(Data(hex: vector.host_nonce)), port: port)
    let hostProof = try #require(Data(hex: vector.host_proof))
    #expect(handshake.verifies(hostProof: hostProof, key: key))
    #expect(handshake.clientProof(key: key).hex == vector.client_proof)

    var relayed = handshake
    relayed.port = port &+ 1
    #expect(!relayed.verifies(hostProof: hostProof, key: key))
    // A host proof is not a client proof.
    #expect(handshake.clientProof(key: key) != hostProof)
}

@Test("RIG-PRIV-001: the handshake proofs match the shared vector and bind the port")
func inlineVector() throws {
    let nonce = { (byte: String) in String(repeating: byte, count: 32) }
    try check(
        Case(
            key: "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f",
            device_id: "phone-1", client_nonce: nonce("c1"), host_nonce: nonce("1f"),
            host_proof: "66daaafdefab039d0a2d02a522bcdd9da0aa666c0a2fc96da83f908a45c983fd",
            client_proof: "2176e085121843eeb6b78771bdb147717f3a30e64681a219b5fe018a658cc738",
            endpoint: .init(port: 49152)),
        port: 49152)
}

@Test("RIG-PRIV-001: every shared handshake vector with a port matches", .enabled(if: vectors != nil))
func sharedVectors() throws {
    struct File: Decodable { var cases: [Case] }
    let file = try JSONDecoder().decode(File.self, from: Data(contentsOf: try #require(vectors)))
    let overPorts = file.cases.filter { $0.endpoint.port != nil }
    try #require(!overPorts.isEmpty)
    for vector in overPorts {
        try check(vector, port: try #require(vector.endpoint.port))
    }
}
