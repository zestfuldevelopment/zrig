import Foundation
import Network

/// An ordered byte stream to the host.
public protocol Transport: Sendable {
    func send(_ bytes: Data) async throws
    /// Nil once the peer has closed.
    func receive() async throws -> Data?
    /// Ends the stream and releases any pending `receive`.
    func close()
}

/// TCP to a host on this machine. M0 goes no further than loopback.
public final class LoopbackTransport: Transport {
    private let connection: NWConnection

    private init(connection: NWConnection) {
        self.connection = connection
    }

    public static func connect(port: UInt16) async throws -> LoopbackTransport {
        guard let port = NWEndpoint.Port(rawValue: port) else { throw POSIXError(.EINVAL) }
        let connection = NWConnection(host: "127.0.0.1", port: port, using: .tcp)
        try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { (ready: CheckedContinuation<Void, any Error>) in
                // The handler runs on one queue, and is removed once it has answered.
                connection.stateUpdateHandler = { [weak connection] state in
                    let result: Result<Void, any Error>
                    switch state {
                    case .ready: result = .success(())
                    // A refused connection waits for the network to change.
                    case .waiting(let error), .failed(let error): result = .failure(error)
                    case .cancelled: result = .failure(CancellationError())
                    default: return
                    }
                    connection?.stateUpdateHandler = nil
                    if case .failure = result { connection?.cancel() }
                    ready.resume(with: result)
                }
                connection.start(queue: DispatchQueue(label: "zrig.transport"))
            }
        } onCancel: {
            connection.cancel()
        }
        return LoopbackTransport(connection: connection)
    }

    public func send(_ bytes: Data) async throws {
        try await withCheckedThrowingContinuation { (sent: CheckedContinuation<Void, any Error>) in
            connection.send(
                content: bytes,
                completion: .contentProcessed { error in
                    if let error { sent.resume(throwing: error) } else { sent.resume() }
                })
        }
    }

    public func receive() async throws -> Data? {
        try await withCheckedThrowingContinuation { (received: CheckedContinuation<Data?, any Error>) in
            connection.receive(minimumIncompleteLength: 1, maximumLength: 64 * 1024) { data, _, ended, error in
                if let data, !data.isEmpty {
                    received.resume(returning: data)
                } else if let error {
                    received.resume(throwing: error)
                } else {
                    received.resume(returning: ended ? nil : Data())
                }
            }
        }
    }

    public func close() {
        connection.cancel()
    }
}
