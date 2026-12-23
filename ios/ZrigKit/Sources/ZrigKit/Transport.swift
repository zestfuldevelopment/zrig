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
        let ready = Gate()
        connection.stateUpdateHandler = { state in
            switch state {
            case .ready: ready.open(.success(()))
            // A refused connection waits for the network to change.
            case .waiting(let error), .failed(let error): ready.open(.failure(error))
            case .cancelled: ready.open(.failure(CancellationError()))
            default: break
            }
        }
        do {
            try await withTaskCancellationHandler {
                connection.start(queue: DispatchQueue(label: "zrig.transport"))
                try await ready.wait()
            } onCancel: {
                // Not left to the state handler: a connection cancelled before it
                // has started may report nothing at all.
                ready.open(.failure(CancellationError()))
                connection.cancel()
            }
        } catch {
            connection.cancel()
            throw error
        }
        connection.stateUpdateHandler = nil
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

/// One waiter, resumed by whichever result arrives first, before or after it
/// starts waiting.
private final class Gate: @unchecked Sendable {
    private let lock = NSLock()
    private var result: Result<Void, any Error>?
    private var waiter: CheckedContinuation<Void, any Error>?

    func open(_ result: Result<Void, any Error>) {
        lock.lock()
        defer { lock.unlock() }
        guard self.result == nil else { return }
        self.result = result
        waiter?.resume(with: result)
        waiter = nil
    }

    func wait() async throws {
        try await withCheckedThrowingContinuation { continuation in
            lock.lock()
            defer { lock.unlock() }
            if let result { continuation.resume(with: result) } else { waiter = continuation }
        }
    }
}
