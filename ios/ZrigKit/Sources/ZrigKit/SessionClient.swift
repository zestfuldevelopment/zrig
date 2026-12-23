import CryptoKit
import Foundation
import Network

/// What a device needs to reach its host. Never prints the key.
public struct DeviceCredential: Sendable, CustomStringConvertible, CustomReflectable {
    public let port: UInt16
    public let deviceID: String
    let key: SymmetricKey

    public init?(port: UInt16, deviceID: String, keyHex: String) {
        guard !deviceID.isEmpty, let key = Data(hex: keyHex), !key.isEmpty else { return nil }
        self.port = port
        self.deviceID = deviceID
        self.key = SymmetricKey(data: key)
    }

    public var description: String { "DeviceCredential(\(deviceID), port \(port))" }
    public var customMirror: Mirror { Mirror(self, children: ["port": port, "deviceID": deviceID]) }
}

/// One session over one connection at a time: authenticate, attach from the last
/// applied event, apply what arrives, and start again when the connection drops.
public actor SessionClient: SessionSource {
    public typealias Connect = @Sendable () async throws -> any Transport
    /// Waits before the given retry, counted from zero.
    public typealias Pause = @Sendable (Int) async throws -> Void

    private let credential: DeviceCredential
    private let connect: Connect
    private let pause: Pause
    /// How long the host has to get from the first frame to the attach reply.
    private let patience: Duration
    /// How long a host that pings may send nothing.
    private let silence: Duration

    private var replica: Replica
    private var outbox = Outbox()
    private var actor: ActorID?
    private var problem: CommandProblem?
    private var transport: (any Transport)?
    private var continuation: AsyncStream<SessionUpdate>.Continuation?
    private var retries = 0
    /// How many frames could not be read. Going live does not reset it, or one
    /// bad frame in every replay would keep the client in a fast loop.
    private var unreadable = 0
    private var unread = false
    private var active = true
    private var woken: AsyncStream<Void>.Continuation?
    private var retryAsked = false
    /// Commands whose outcome is unknown, until the state shows them.
    private var doubtful: [Command] = []
    private var open: (any Transport)?
    private var attaches = 0
    private var behind: UInt64 = 0

    public init(
        session: SessionID, credential: DeviceCredential, patience: Duration = .seconds(10),
        silence: Duration = .seconds(45), connect: Connect? = nil,
        pause: @escaping Pause = { try await Task.sleep(for: .milliseconds(min(10_000, 500 << min($0, 5)))) }
    ) {
        replica = Replica(session: session)
        self.credential = credential
        self.patience = patience
        self.silence = silence
        let port = credential.port
        self.connect = connect ?? { try await LoopbackTransport.connect(port: port) }
        self.pause = pause
    }

    public nonisolated func updates() -> AsyncStream<SessionUpdate> {
        AsyncStream { continuation in
            let task = Task { await self.run(continuation) }
            continuation.onTermination = { _ in task.cancel() }
        }
    }

    private func publish() {
        // Nothing follows a revocation, so what is unanswered stays unanswered.
        // Anything the state does not show may or may not have run.
        if isRevoked {
            let left = outbox.abandon(replica.session)
            doubt(left.filter { command in actor.map { !replica.state.shows(command.id, by: $0) } ?? true })
        }
        // A message, a decision or an interrupt of ours with the command's ID
        // shows that it was accepted after all.
        if replica.sync == .live, let actor {
            doubtful.removeAll { replica.state.shows($0.id, by: actor) }
        }
        let view =
            actor.map { replica.checkpoint(for: $0) }
            ?? Checkpoint(cursor: replica.cursor, sync: replica.sync, state: replica.state)
        let sending = outbox.pending.contains { $0.body.target == CommandBody.submitTarget }
        continuation?.yield(
            SessionUpdate(
                view: view, problem: problem, outcomeUnknown: !doubtful.isEmpty, sending: sending,
                attaches: attaches, behind: behind))
    }

    /// These are never sent again, and nobody knows whether they ran.
    private func doubt(_ commands: [Command]) {
        doubtful += commands
    }

    /// Closed for a reason that only a person may try past.
    private var isOver: Bool {
        if case .closed(let reason) = replica.sync { reason.isFinal } else { false }
    }

    private var isRevoked: Bool { replica.sync == .closed(.revoked) }

    private func run(_ continuation: AsyncStream<SessionUpdate>.Continuation) async {
        self.continuation = continuation
        publish()
        while !Task.isCancelled && !isRevoked {
            if !active || (isOver && !retryAsked) {
                await untilWoken()
                continue
            }
            retryAsked = false
            do {
                let transport = try await connect()
                open = transport
                defer {
                    transport.close()
                    open = nil
                    self.transport = nil
                }
                // It may have been set aside while connecting.
                if active { try await serve(transport) }
            } catch {
                // Every failure ends the connection the same way.
            }
            replica.disconnected()
            publish()
            if isOver {
                retries = 0
                continue
            }
            // Closed on purpose, so there is nothing to back off from.
            if !active {
                retries = 0
                continue
            }
            do { try await pause(unread ? max(retries, unreadable) : retries) } catch { break }
            unread = false
            retries += 1
        }
        continuation.finish()
    }

    // `async` so that this, and not the protocol's default, is chosen in async code.
    public func setActive(_ active: Bool) async {
        self.active = active
        if active {
            woken?.finish()
        } else {
            open?.close()
        }
    }

    public func retry() async {
        guard isOver && !isRevoked else { return }
        retryAsked = true
        woken?.finish()
    }

    private func untilWoken() async {
        let (signal, continuation) = AsyncStream<Void>.makeStream()
        woken = continuation
        // Ends when `setActive` or `retry` finishes it, or the task is cancelled.
        for await _ in signal {}
    }

    private struct Drop: Error {}

    private struct AuthFrame: Encodable {
        struct Body: Encodable {
            var device_id: String?
            var nonce: String?
            var proof: String?
        }
        var kind: String
        var body: Body
    }

    /// Returns or throws when this connection is finished with.
    private func serve(_ transport: any Transport) async throws {
        let patience = patience
        let watchdog = Task {
            try await Task.sleep(for: patience)
            transport.close()
        }
        defer { watchdog.cancel() }

        var reader = FrameReader(transport: transport)

        let nonce = SymmetricKey(size: .bits256).withUnsafeBytes { Data($0) }
        try await write(
            AuthFrame(kind: "auth", body: .init(device_id: credential.deviceID, nonce: nonce.hex)), to: transport)
        let challenge = try await reader.next()
        if challenge["kind"] == .string("closed") {
            // Nothing has proved this is the host, so only the refusal of an
            // unknown device is taken as final. A revoked device is told later.
            if challenge["body"]?["reason"] == .string(CloseReason.unauthorized.rawValue) {
                replica.receive(try HostFrame(challenge))
            }
            throw Drop()
        }
        guard challenge["kind"] == .string("challenge"),
            case .string(let hostNonce) = challenge["body"]?["nonce"],
            case .string(let hostProof) = challenge["body"]?["proof"],
            let hostNonce = Data(hex: hostNonce), let hostProof = Data(hex: hostProof)
        else { throw Drop() }
        let handshake = Handshake(
            deviceID: credential.deviceID, clientNonce: nonce, hostNonce: hostNonce, port: credential.port)
        // Say nothing more to a peer that does not hold the key.
        guard handshake.verifies(hostProof: hostProof, key: credential.key) else { throw Drop() }

        reader.decoder.limit = FrameLimit.fromHost
        try await write(
            AuthFrame(kind: "proof", body: .init(proof: handshake.clientProof(key: credential.key).hex)),
            to: transport)
        try await write(ClientFrame.hello(Hello(client: "zrig-ios")), to: transport)

        var welcomed = false
        while !welcomed {
            let frame = try HostFrame(try await reader.next())
            switch frame {
            case .welcome(let welcome):
                guard welcome.schema == 0 else {
                    replica.receive(.closed(Closed(reason: .unsupportedSchema)))
                    return
                }
                actor = welcome.actor
                welcomed = true
            case .closed:
                replica.receive(frame)
                return
            default:
                continue
            }
        }

        // The number of the attach that has no answer yet.
        var asked = try await attach(over: transport)
        // Unanswered commands go again once on each connection.
        var resent = false
        self.transport = transport
        // Set once the host has pinged, which shows that it keeps the connection
        // busy. Until it does, silence proves nothing.
        var hostPings = false
        var asksAgain = 0
        var silent: Task<Void, any Error>?
        defer { silent?.cancel() }

        while !Task.isCancelled {
            let frame: HostFrame
            do {
                frame = try HostFrame(parsing: try await reader.payload())
            } catch let error where !(error is CancellationError || error is NWError) {
                // Bytes that are no frame, or a frame that is not the contract's.
                replica.unreadable()
                // It may have said that the log went back.
                doubt(outbox.abandon(replica.session))
                unread = true
                unreadable += 1
                publish()
                return
            }
            if case .ping(let ping) = frame {
                hostPings = true
                try await write(ClientFrame.pong(ping), to: transport)
            }
            if hostPings {
                silent?.cancel()
                let silence = silence
                silent = Task {
                    try await Task.sleep(for: silence)
                    transport.close()
                }
            }
            let applied = replica.cursor?.sequence ?? 0
            let delivery = replica.receive(frame)
            var resend: [Command] = []
            switch frame {
            case .attached(let attached) where attached.session == replica.session && attached.attach == asked:
                asked = nil
                watchdog.cancel()
                attaches += 1
                behind = attached.head > applied ? attached.head - applied : 0
                guard case .attached(let confirmed) = delivery else { break }
                let pending = outbox.attached(attached, confirmed: confirmed)
                doubt(pending.unknown)
                if !resent { resend = pending.resend }
                resent = true
            // A result that stops the replica cannot be believed. Its command
            // stays in the outbox and is given up below, outcome unknown.
            case .result(let result) where delivery != .stopped:
                if let command = outbox.resolve(result) {
                    switch result.outcome {
                    case .accepted: break
                    case .rejected(let reason): problem = .rejected(reason)
                    // An earlier copy may have run before the log went back.
                    case .refused(.fenced), .refused(.wrongIncarnation): doubt([command])
                    case .refused(let reason): problem = .refused(reason)
                    }
                }
            default:
                break
            }
            // What the host no longer continues from, it may not have kept.
            if case .resync = replica.sync { doubt(outbox.abandon(replica.session)) }
            publish()
            // While an attach is unanswered the replica may still show why the
            // last connection closed, so the frame is what says this one is over.
            if case .closed = frame { return }
            switch replica.sync {
            case .live: retries = 0
            // Ask again on the same connection: from the last applied event
            // after a gap, from nothing after a conflict. A host that keeps
            // getting it wrong is left, so that the pauses grow.
            case .gap, .resync:
                asksAgain += 1
                if asksAgain > 3 { return }
                asked = try await attach(over: transport)
                publish()
            case .closed, .catchingUp: break
            }
            for command in resend {
                try await write(ClientFrame.command(command), to: transport)
            }
        }
    }

    private func attach(over transport: any Transport) async throws -> UInt64? {
        let attach = replica.attach()
        try await write(ClientFrame.attach(attach), to: transport)
        return attach.attach
    }

    private func write(_ frame: some Encodable, to transport: any Transport) async throws {
        try await transport.send(encodeFrame(JSONEncoder().encode(frame), limit: FrameLimit.toHost))
    }

    @discardableResult
    public func send(_ intent: SessionIntent, on seen: Checkpoint) async -> Bool {
        guard let actor, let transport else { return false }
        let view = replica.checkpoint(for: actor)
        func stamp(_ view: Checkpoint) -> [String?] {
            [view.cursor?.incarnation.text, view.state.actors.first { $0.id == actor }?.fence.text]
        }
        // The command has to name what the person acted on, and the host turns
        // that down once either has changed.
        guard stamp(seen) == stamp(view) else {
            problem = .outOfDate
            publish()
            return false
        }
        let body: CommandBody
        switch intent {
        case .submit(let text):
            guard view.allows(.submit) else { return false }
            body = .submit(Submit(text: WireString(text)))
        case .interrupt(let turn):
            guard view.allows(.interrupt(turn)) else { return false }
            body = .interrupt(Interrupt(turn: turn))
        case .decide(let request, let revision, let digest, let answer):
            guard view.allows(.decide(request, revision: revision)) else { return false }
            body = .decide(Decide(request: request, revision: revision, digest: digest, answer: answer))
        }
        // The view still offers an action until its event arrives. Asking twice
        // while the first is unanswered sends one command.
        guard !outbox.pending.contains(where: { $0.body.target == body.target }),
            let command = replica.command(
                for: actor, id: CommandID("cmd_\(UUID().uuidString.lowercased())")!, body: body)
        else { return false }
        problem = nil
        if let encoded = try? JSONEncoder().encode(ClientFrame.command(command)), encoded.count > FrameLimit.toHost {
            problem = .tooLarge
            publish()
            return false
        }
        outbox.add(command)
        publish()
        // If this fails, the command is pending and goes again after attaching.
        try? await write(ClientFrame.command(command), to: transport)
        return true
    }
}

extension CommandBody {
    fileprivate static let submitTarget = "submit"

    fileprivate var target: String {
        switch self {
        case .submit: Self.submitTarget
        case .interrupt(let interrupt): "interrupt \(interrupt.turn)"
        case .decide(let decide): "decide \(decide.request)"
        }
    }
}

/// Whole frames from a byte stream, parsed strictly.
private struct FrameReader: Sendable {
    let transport: any Transport
    var decoder = FrameDecoder()

    mutating func next() async throws -> JSONValue {
        try StrictJSON.parse(try await payload())
    }

    mutating func payload() async throws -> Data {
        while true {
            if let payload = try decoder.next() { return payload }
            let transport = transport
            let bytes = try await withTaskCancellationHandler {
                try await transport.receive()
            } onCancel: {
                transport.close()
            }
            guard let bytes else { throw CancellationError() }
            decoder.append(bytes)
        }
    }
}
