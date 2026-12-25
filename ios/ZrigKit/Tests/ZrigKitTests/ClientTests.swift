import CryptoKit
import Foundation
import Network
import Testing
@testable import ZrigKit

// A stand-in host in this process. It follows the handshake as the host owner
// described it and sends what each test tells it to. It is not the real host.

private let keyHex = String(repeating: "0a", count: 32)
private let port: UInt16 = 49152
private let credential = DeviceCredential(port: port, deviceID: "phone-1", keyHex: keyHex)!
private let session = SessionID("ses_1")!

extension SessionUpdate {
    /// Something of which nobody knows whether it ran.
    fileprivate var outcomeUnknown: Bool { notices.contains { $0.outcome == nil } }
}

private final class Pipe: Transport, @unchecked Sendable {
    let fromClient: AsyncStream<Data>.Continuation
    let sent: AsyncStream<Data>
    let toClient: AsyncStream<Data>.Continuation
    // One consumer: the client's read loop.
    private var replies: AsyncStream<Data>.Iterator

    init() {
        (sent, fromClient) = AsyncStream.makeStream()
        let (stream, continuation) = AsyncStream<Data>.makeStream()
        replies = stream.makeAsyncIterator()
        toClient = continuation
    }

    func send(_ bytes: Data) async throws { fromClient.yield(bytes) }
    func receive() async throws -> Data? { await replies.next() }
    func close() {
        toClient.finish()
        fromClient.finish()
    }
}

/// The host's end of one connection.
private struct Peer {
    let pipe: Pipe
    var received: AsyncStream<Data>.Iterator
    var decoder = FrameDecoder(limit: FrameLimit.toHost)
    /// The number in the client's latest attach.
    var number: Int64 = 0

    init(_ pipe: Pipe) {
        self.pipe = pipe
        received = pipe.sent.makeAsyncIterator()
    }

    /// Nil once the client has closed.
    mutating func read() async throws -> JSONValue? {
        while true {
            if let payload = try decoder.next() { return try StrictJSON.parse(payload) }
            guard let bytes = await received.next() else { return nil }
            decoder.append(bytes)
        }
    }

    mutating func expect(_ kind: String) async throws -> JSONValue {
        let frame = try #require(try await read())
        try #require(frame["kind"] == .string(kind))
        return try #require(frame["body"])
    }

    func write(_ text: String) throws {
        pipe.toClient.yield(try encodeFrame(Data(text.utf8), limit: FrameLimit.fromHost))
    }

    /// Answers the handshake with a proof made from `key`.
    mutating func challenge(key: String = keyHex) async throws {
        let auth = try await expect("auth")
        guard case .string(let nonce) = auth["nonce"] else { throw CancellationError() }
        let handshake = Handshake(
            deviceID: "phone-1", clientNonce: try #require(Data(hex: nonce)),
            hostNonce: Data(repeating: 7, count: 32), port: port)
        // The host's proof differs from the client's only by label.
        var message = Data("zrig-host-v0\u{0}phone-1\u{0}".utf8)
        message.append(handshake.clientNonce)
        message.append(handshake.hostNonce)
        message.append(contentsOf: [UInt8(port >> 8), UInt8(port & 0xff)])
        let proof = Data(
            HMAC<SHA256>.authenticationCode(
                for: message, using: SymmetricKey(data: try #require(Data(hex: key)))))
        try write(
            #"{"kind":"challenge","body":{"nonce":"\#(handshake.hostNonce.hex)","proof":"\#(proof.hex)"}}"#)
    }

    /// Authenticates and welcomes, and returns the client's attach.
    mutating func welcome() async throws -> JSONValue {
        try await challenge()
        _ = try await expect("proof")
        let hello = try await expect("hello")
        #expect(hello["credential"] == nil)
        try write(#"{"kind":"welcome","body":{"schema":0,"actor":"act_phone"}}"#)
        return try await nextAttach()
    }

    mutating func nextAttach() async throws -> JSONValue {
        let attach = try await expect("attach")
        guard case .integer(let number) = attach["attach"] else { throw CancellationError() }
        self.number = number
        return attach
    }

    func attached(head: Int, next: String = "events", incarnation: String = "inc_1") throws {
        try write(
            #"{"kind":"attached","body":{"session":"ses_1","attach":\#(number),"incarnation":"\#(incarnation)","head":\#(head),"next":"\#(next)"}}"#)
    }

    func event(
        _ sequence: Int, _ kind: String, _ body: String, incarnation: String = "inc_1", ends: Bool = true
    ) throws {
        try write(
            #"{"kind":"event","body":{"schema":0,"session":"ses_1","cursor":{"incarnation":"\#(incarnation)","sequence":\#(sequence)},"id":"e\#(sequence)","at":1,"kind":"\#(kind)","skippable":false,"ends_commit":\#(ends),"body":\#(body)}}"#)
    }

    /// A session with one pending approval.
    func history(head: Int = 5, command: String = "ls") throws {
        try attached(head: head)
        try event(1, "session.created", "{}")
        try event(2, "actor.admitted", #"{"actor":"act_phone","label":"Phone","can":["submit","decide","interrupt"]}"#)
        try event(3, "run.starting", #"{"run":1,"label":"r"}"#)
        try event(4, "run.ready", #"{"run":1,"capabilities":{}}"#)
        try event(5, "request.opened", asking(for: command))
    }

    func drop() { pipe.toClient.finish() }
}

/// A client whose every connection is handed to the test.
private struct Harness {
    let client: SessionClient
    var connections: AsyncStream<Pipe>.Iterator
    var updates: AsyncStream<SessionUpdate>.Iterator
    /// The retry number of every wait before connecting again.
    var pauses: AsyncStream<Int>.Iterator

    init(silence: Duration = .seconds(45)) {
        let (stream, continuation) = AsyncStream<Pipe>.makeStream()
        let (waits, waiting) = AsyncStream<Int>.makeStream()
        client = SessionClient(
            session: session, credential: credential, silence: silence,
            connect: {
                let pipe = Pipe()
                continuation.yield(pipe)
                return pipe
            },
            pause: { waiting.yield($0) })
        pauses = waits.makeAsyncIterator()
        connections = stream.makeAsyncIterator()
        updates = client.updates().makeAsyncIterator()
    }

    mutating func connection() async throws -> Peer {
        Peer(try #require(await connections.next()))
    }

    mutating func until(_ matches: (SessionUpdate) -> Bool) async throws -> SessionUpdate {
        while let update = await updates.next() {
            if matches(update) { return update }
        }
        throw CancellationError()
    }
}

private let request = RequestID("req_1")!
private let decide = SessionAction.decide(request, revision: 1)
/// The approval in `history`, with the digest that a host gives it.
private func asking(for command: String) throws -> String {
    try withDigest(
        #"{"request":"req_1","revision":1,"digest":"d","ask":{"kind":"approval","operation":{"kind":"command","command":"\#(command)"},"access":"no_marker","options":[{"id":"allow","label":"Allow","effect":"allow","scope":"once","ends_turn":false}]}}"#)
}
private let digest = try! json(asking(for: "ls"))["ask"]!.digest
private let allow = SessionIntent.decide(request, revision: 1, digest: digest, answer: .option(OptionID("allow")!))

@Test("RIG-EVT-001: a dropped connection attaches again from the last applied event", .timeLimit(.minutes(1)))
func reconnectReplaysMissing() async throws {
    var harness = Harness()
    var first = try await harness.connection()
    let attach = try await first.welcome()
    #expect(attach["after"] == nil)
    try first.history()
    let live = try await harness.until { $0.view.sync == .live && $0.view.state.requests.count == 1 }
    #expect(live.view.allows(decide))

    first.drop()
    let dropped = try await harness.until { $0.view.sync == .closed(.disconnected) }
    #expect(dropped.view.controls.actions.isEmpty)
    #expect(dropped.view.state.requests.count == 1)

    var second = try await harness.connection()
    let again = try await second.welcome()
    #expect(again["after"]?["cursor"]?["sequence"] == .integer(5))
    #expect(again["after"]?["event"] == .string("e5"))
    try second.attached(head: 6)
    try second.event(6, "item.added", #"{"item":"i","kind":"agent_message","text":"missed"}"#)
    let replayed = try await harness.until { $0.view.sync == .live && $0.view.cursor?.sequence == 6 }
    #expect(replayed.view.state.items.count == 1)
    #expect(replayed.view.state.requests.count == 1)
}

@Test("RIG-CMD-001: an unanswered decision is sent again unchanged, once", .timeLimit(.minutes(1)))
func resendsAfterReconnect() async throws {
    var harness = Harness()
    var first = try await harness.connection()
    _ = try await first.welcome()
    try first.history()
    let live = try await harness.until { $0.view.sync == .live && $0.view.allows(decide) }
    await harness.client.send(allow, on: live.view)
    await harness.client.send(allow, on: live.view)
    let command = try await first.expect("command")
    #expect(command["body"]?["digest"] == .string(digest.text))
    first.drop()

    var second = try await harness.connection()
    _ = try await second.welcome()
    try second.attached(head: 5)
    let resent = try await second.expect("command")
    #expect(resent == command)
    guard case .string(let id) = command["id"] else { throw CancellationError() }
    try second.write(
        #"{"kind":"result","body":{"session":"ses_1","command":"\#(id)","status":"rejected","reason":"already_decided","sequence":5}}"#)
    let answered = try await harness.until { !$0.notices.isEmpty }
    #expect(answered.notices.map(\.outcome) == [.rejected(.alreadyDecided)])
    second.drop()

    // Answered, so it does not go a third time: the next frame after attaching
    // is the end of the stream.
    var third = try await harness.connection()
    _ = try await third.welcome()
    try third.attached(head: 5)
    _ = try await harness.until { $0.view.sync == .live }
    third.drop()
    #expect(try await third.read() == nil)
}

@Test("RIG-CMD-001: after divergence a command is not sent again and its outcome is unknown", .timeLimit(.minutes(1)))
func divergedIsUnknown() async throws {
    var harness = Harness()
    var first = try await harness.connection()
    _ = try await first.welcome()
    try first.history()
    let live = try await harness.until { $0.view.sync == .live && $0.view.allows(decide) }
    await harness.client.send(allow, on: live.view)
    _ = try await first.expect("command")
    first.drop()

    var second = try await harness.connection()
    _ = try await second.welcome()
    try second.attached(head: 5, next: "diverged")
    // Said once the client is live again, and not before.
    let catchingUp = try await harness.until { $0.attaches == 2 }
    #expect(catchingUp.notices.isEmpty)
    // The view is told, so that no card keeps what was typed for the old history.
    #expect(catchingUp.history == live.history + 1)
    // The old request is still shown while the state loads. A tap counts for nothing.
    #expect(await harness.client.send(allow, on: live.view) == false)
    try second.write(
        #"{"kind":"snapshot","body":{"schema":0,"session":"ses_1","attach":\#(second.number),"cursor":{"incarnation":"inc_1","sequence":5},"event":"r5","state":{"actors":[{"id":"act_phone","label":"Phone","can":["submit"],"revoked":false,"fence":"r5"}],"turns":[],"items":[],"requests":[],"unsupported":[]}}}"#)
    let update = try await harness.until { $0.view.sync == .live }
    #expect(update.notices.map(\.outcome) == [nil])
    #expect(update.problem == nil)
    second.drop()
    #expect(try await second.read() == nil)
}

@Test("RIG-AUTH-003, RIG-CMD-001: an Allow is not carried to another command under the same request ID", .timeLimit(.minutes(1)))
func allowStaysWithItsCommand() async throws {
    var harness = Harness()
    var first = try await harness.connection()
    _ = try await first.welcome()
    try first.history()
    let live = try await harness.until { $0.view.sync == .live && $0.view.allows(decide) }
    // Under way when the connection goes.
    await harness.client.send(allow, on: live.view)
    _ = try await first.expect("command")
    first.drop()

    // The log was restored from a copy, in which req_1 asks for something else.
    var second = try await harness.connection()
    _ = try await second.welcome()
    try second.attached(head: 4)
    _ = try await second.nextAttach()
    try second.history(command: "rm -r build")
    let changed = try await harness.until { $0.attaches == 3 && $0.view.sync == .live }
    #expect(changed.notices.map(\.outcome) == [nil])
    #expect(changed.view.allows(decide))
    // A tap that was made on the old card.
    #expect(await harness.client.send(allow, on: changed.view) == false)
    _ = try await harness.until { $0.problem == .outOfDate }
    second.drop()
    // Neither the first Allow nor this one went to the host.
    #expect(try await second.read() == nil)
}

@Test("RIG-CMD-001, RIG-EVT-005: an accepted message that a restored log lost is unknown", .timeLimit(.minutes(1)))
func acceptedThenLostIsUnknown() async throws {
    var harness = Harness()
    var first = try await harness.connection()
    _ = try await first.welcome()
    try first.history()
    let live = try await harness.until { $0.view.sync == .live && $0.view.allows(.submit) }
    #expect(await harness.client.send(.submit(text: "hi"), on: live.view))
    guard case .string(let id) = try await first.expect("command")["id"] else { throw CancellationError() }
    // Accepted, and the connection is gone before its events arrive.
    try first.write(#"{"kind":"result","body":{"session":"ses_1","command":"\#(id)","status":"accepted","sequence":6}}"#)
    first.drop()

    // The log was restored from a copy without it.
    var second = try await harness.connection()
    _ = try await second.welcome()
    try second.attached(head: 5)
    let again = try await second.nextAttach()
    #expect(again["after"] == nil)
    try second.history()
    // The third attach answered: the second was refused, its head being lower.
    let reloaded = try await harness.until { $0.attaches == 3 && $0.view.sync == .live }
    #expect(reloaded.view.state.items.isEmpty)
    #expect(reloaded.outcomeUnknown)
    second.drop()
    #expect(try await second.read() == nil)
}

@Test("RIG-EVT-001: after a gap the client attaches again from what it applied", .timeLimit(.minutes(1)))
func gapAttachesAgain() async throws {
    var harness = Harness()
    var peer = try await harness.connection()
    _ = try await peer.welcome()
    try peer.history()
    try peer.event(7, "item.added", #"{"item":"i","kind":"notice","text":"later"}"#)

    let again = try await peer.nextAttach()
    #expect(again["attach"] == .integer(2))
    #expect(again["after"]?["cursor"]?["sequence"] == .integer(5))
    try peer.attached(head: 7)
    try peer.event(6, "item.added", #"{"item":"h","kind":"notice","text":"earlier"}"#)
    try peer.event(7, "item.added", #"{"item":"i","kind":"notice","text":"later"}"#)
    let update = try await harness.until { $0.view.sync == .live && $0.view.cursor?.sequence == 7 }
    #expect(update.view.state.items.map(\.text) == ["earlier", "later"])
}

@Test("RIG-EVT-001, RIG-CMD-001: a new log incarnation is reloaded from nothing", .timeLimit(.minutes(1)))
func newIncarnation() async throws {
    var harness = Harness()
    var peer = try await harness.connection()
    _ = try await peer.welcome()
    try peer.history()
    let live = try await harness.until { $0.view.sync == .live && $0.view.allows(decide) }
    await harness.client.send(allow, on: live.view)
    _ = try await peer.expect("command")
    try peer.event(6, "session.restarted", "{}", incarnation: "inc_2")

    let again = try await peer.nextAttach()
    #expect(again["after"] == nil)
    try peer.attached(head: 1, incarnation: "inc_2")
    try peer.event(1, "session.created", "{}", incarnation: "inc_2")
    let update = try await harness.until { $0.view.sync == .live && $0.view.cursor?.incarnation.text == "inc_2" }
    #expect(update.view.state.requests.isEmpty)
    #expect(update.outcomeUnknown)
    peer.drop()
    #expect(try await peer.read() == nil)
}

@Test("RIG-EVT-003: a frame that cannot be read means starting from nothing", .timeLimit(.minutes(1)))
func unreadableFrame() async throws {
    var harness = Harness()
    var first = try await harness.connection()
    _ = try await first.welcome()
    try first.history()
    _ = try await harness.until { $0.view.sync == .live && $0.view.allows(decide) }
    try first.write(#"{"kind":"event","body":{"schema":0,"title":null}}"#)
    let stopped = try await harness.until { $0.view.sync == .resync(.invalid) }
    #expect(stopped.view.controls.actions.isEmpty)

    var second = try await harness.connection()
    let again = try await second.welcome()
    #expect(again["after"] == nil)

    // Going live in between does not shorten the next wait.
    try second.history()
    _ = try await harness.until { $0.view.sync == .live }
    try second.write("not a frame")
    _ = try await harness.until { $0.view.sync == .resync(.invalid) }
    #expect(await harness.pauses.next() == 1)
    #expect(await harness.pauses.next() == 2)
}

@Test("A host that pings is answered, and left once it goes silent", .timeLimit(.minutes(1)))
func heartbeat() async throws {
    var harness = Harness(silence: .milliseconds(200))
    var first = try await harness.connection()
    _ = try await first.welcome()
    try first.history()
    _ = try await harness.until { $0.view.sync == .live }
    try first.write(#"{"kind":"ping","body":{"n":41}}"#)
    let pong = try await first.expect("pong")
    #expect(pong["n"] == .integer(41))
    #expect(try await first.read() == nil)

    var second = try await harness.connection()
    _ = try await second.welcome()
}

@Test("A client set aside closes, and on return resumes from what it applied", .timeLimit(.minutes(1)))
func setAside() async throws {
    var harness = Harness()
    var first = try await harness.connection()
    _ = try await first.welcome()
    try first.history()
    _ = try await harness.until { $0.view.sync == .live && $0.attaches == 1 }

    await harness.client.setActive(false)
    #expect(try await first.read() == nil)
    let away = try await harness.until { $0.view.sync == .closed(.disconnected) }
    #expect(away.view.controls.actions.isEmpty)

    await harness.client.setActive(true)
    var second = try await harness.connection()
    let again = try await second.welcome()
    #expect(again["after"]?["cursor"]?["sequence"] == .integer(5))
    try second.attached(head: 6)
    try second.event(6, "item.added", #"{"item":"i","kind":"notice","text":"while away"}"#)
    let back = try await harness.until { $0.view.sync == .live && $0.attaches == 2 }
    #expect(back.view.cursor?.sequence == 6)
    #expect(back.behind == 1)
}

@Test("RIG-PRIV-001: a peer without the key is told nothing and cannot end the client", .timeLimit(.minutes(1)))
func impostor() async throws {
    var harness = Harness()
    var first = try await harness.connection()
    try await first.challenge(key: String(repeating: "0b", count: 32))
    #expect(try await first.read() == nil)

    var second = try await harness.connection()
    _ = try await second.expect("auth")
    try second.write(#"{"kind":"closed","body":{"reason":"revoked"}}"#)
    #expect(try await second.read() == nil)

    // Still trying.
    var third = try await harness.connection()
    _ = try await third.expect("auth")
}

@Test("RIG-AUTH-002: a revoked device is told after authenticating and stops", .timeLimit(.minutes(1)))
func revokedStops() async throws {
    var harness = Harness()
    var peer = try await harness.connection()
    try await peer.challenge()
    _ = try await peer.expect("proof")
    _ = try await peer.expect("hello")
    try peer.write(#"{"kind":"closed","body":{"reason":"revoked"}}"#)
    let closed = try await harness.until { $0.view.sync == .closed(.revoked) }
    #expect(closed.view.controls.actions.isEmpty)
    // The stream ends rather than connecting again.
    #expect(await harness.updates.next() == nil)
}

@Test("The device key is never printed")
func keyIsHidden() {
    var dumped = ""
    dump(credential, to: &dumped)
    #expect(!"\(credential)".contains("0a0a"))
    #expect(!dumped.contains("0a0a"))
}

@Test("The loopback transport carries bytes both ways and reports the end", .timeLimit(.minutes(1)))
func loopback() async throws {
    let parameters = NWParameters.tcp
    parameters.requiredLocalEndpoint = .hostPort(host: "127.0.0.1", port: .any)
    let listener = try NWListener(using: parameters)
    listener.newConnectionHandler = { connection in
        connection.start(queue: .global())
        connection.receive(minimumIncompleteLength: 5, maximumLength: 5) { data, _, _, _ in
            connection.send(
                content: data, contentContext: .finalMessage, isComplete: true,
                completion: .contentProcessed { _ in })
        }
    }
    let ready = AsyncStream<UInt16> { continuation in
        listener.stateUpdateHandler = { state in
            if case .ready = state, let port = listener.port?.rawValue { continuation.yield(port) }
        }
        listener.start(queue: .global())
    }
    var ports = ready.makeAsyncIterator()
    let listening = try #require(await ports.next())
    defer { listener.cancel() }

    let transport = try await LoopbackTransport.connect(port: listening)
    defer { transport.close() }
    try await transport.send(Data("hello".utf8))
    var echoed = Data()
    while let bytes = try await transport.receive() { echoed.append(bytes) }
    #expect(echoed == Data("hello".utf8))
}

// Each of these hung now and then, or could, so one attempt proves little.

@Test("Connecting from an already cancelled task returns", .timeLimit(.minutes(1)))
func cancelledConnect() async throws {
    for _ in 0..<500 {
        let attempt = Task {
            withUnsafeCurrentTask { $0?.cancel() }
            _ = try await LoopbackTransport.connect(port: 9)
        }
        let result = await attempt.result
        #expect(throws: (any Error).self) { try result.get() }
    }
}

@Test("A transport that has been closed still returns from send and receive", .timeLimit(.minutes(1)))
func closedTransport() async throws {
    let parameters = NWParameters.tcp
    parameters.requiredLocalEndpoint = .hostPort(host: "127.0.0.1", port: .any)
    let listener = try NWListener(using: parameters)
    listener.newConnectionHandler = { $0.start(queue: .global()) }
    let ready = AsyncStream<UInt16> { continuation in
        listener.stateUpdateHandler = { state in
            if case .ready = state, let port = listener.port?.rawValue { continuation.yield(port) }
        }
        listener.start(queue: .global())
    }
    var ports = ready.makeAsyncIterator()
    let listening = try #require(await ports.next())
    defer { listener.cancel() }

    for _ in 0..<100 {
        let transport = try await LoopbackTransport.connect(port: listening)
        transport.close()
        // What they report does not matter, only that they come back.
        _ = try? await transport.receive()
        try? await transport.send(Data("late".utf8))

        // And closing releases a receive that is already waiting.
        let waiting = try await LoopbackTransport.connect(port: listening)
        let pending = Task { _ = try? await waiting.receive() }
        await Task.yield()
        waiting.close()
        await pending.value
    }
}

@Test("RIG-EVT-005, RIG-CMD-001: a refusal speaks only for the copy that it answers", .timeLimit(.minutes(1)))
func refusalSpeaksForOneCopy() async throws {
    var harness = Harness()
    var peer = try await harness.connection()
    _ = try await peer.welcome()
    try peer.history()
    let live = try await harness.until { $0.view.sync == .live && $0.view.allows(decide) }
    await harness.client.send(allow, on: live.view)
    let only = try await sent(&peer)
    #expect(only.body["fence"] == .string("e2"))
    // Sent once, so nothing happened.
    try peer.write(
        #"{"kind":"result","body":{"session":"ses_1","command":"\#(only.id)","status":"refused","reason":"fenced"}}"#)
    let refused = try await harness.until { !$0.notices.isEmpty }
    #expect(refused.notices.map(\.outcome) == [.refused(.fenced)])

    #expect(await harness.client.send(.submit(text: "go"), on: refused.view))
    let repeated = try await sent(&peer)
    peer.drop()
    var second = try await harness.connection()
    _ = try await second.welcome()
    try second.attached(head: 5)
    #expect(try await sent(&second).body == repeated.body)
    // Sent twice, and the first copy may have run.
    try second.write(
        #"{"kind":"result","body":{"session":"ses_1","command":"\#(repeated.id)","status":"refused","reason":"fenced"}}"#)
    let unknown = try await harness.until { $0.notices.count == 2 }
    #expect(unknown.notices.map(\.outcome) == [.refused(.fenced), nil])
    #expect(!unknown.sending)
    second.drop()
    #expect(try await second.read() == nil)
}

@Test("RIG-EVT-005: what was seen before a new fence is not sent under it", .timeLimit(.minutes(1)))
func staleViewSendsNothing() async throws {
    var harness = Harness()
    var peer = try await harness.connection()
    _ = try await peer.welcome()
    try peer.history()
    let seen = try await harness.until { $0.view.sync == .live && $0.view.allows(decide) }
    try peer.event(6, "actor.fenced", #"{"actor":"act_phone"}"#)
    _ = try await harness.until { $0.view.cursor?.sequence == 6 }
    await harness.client.send(allow, on: seen.view)
    let refused = try await harness.until { $0.problem != nil }
    #expect(refused.problem == .outOfDate)
    peer.drop()
    #expect(try await peer.read() == nil)
}

@Test("RIG-AUTH-002: a reason it does not know stops the client until a person asks", .timeLimit(.minutes(1)))
func finalReasonWaitsForAPerson() async throws {
    var harness = Harness()
    var first = try await harness.connection()
    _ = try await first.welcome()
    try first.history()
    _ = try await harness.until { $0.view.sync == .live }
    try first.write(#"{"kind":"closed","body":{"reason":"session_unavailable"}}"#)
    let closed = try await harness.until { $0.view.sync == .closed(CloseReason(rawValue: "session_unavailable")) }
    #expect(closed.view.controls.actions.isEmpty)

    await harness.client.retry()
    var second = try await harness.connection()
    let again = try await second.welcome()
    #expect(again["after"]?["cursor"]?["sequence"] == .integer(5))
    // A ping before the answer does not end the attempt.
    try second.write(#"{"kind":"ping","body":{"n":1}}"#)
    _ = try await second.expect("pong")
    try second.attached(head: 5)
    _ = try await harness.until { $0.view.sync == .live }
}

/// The frame a client sends for `intent`, as its ID and body.
private func sent(_ peer: inout Peer) async throws -> (id: String, body: JSONValue) {
    let command = try await peer.expect("command")
    guard case .string(let id) = command["id"] else { throw CancellationError() }
    return (id, command)
}

@Test(
    "RIG-EVT-005, RIG-CMD-001: a result that stops the replica settles nothing", .timeLimit(.minutes(1)),
    arguments: [false, true])
func impossibleResult(ran: Bool) async throws {
    var harness = Harness()
    var peer = try await harness.connection()
    _ = try await peer.welcome()
    try peer.history()
    let live = try await harness.until { $0.view.sync == .live && $0.view.allows(decide) }
    await harness.client.send(allow, on: live.view)
    let command = try await sent(&peer)
    // No commit ends before the first event.
    try peer.write(
        #"{"kind":"result","body":{"session":"ses_1","command":"\#(command.id)","status":"accepted","sequence":0}}"#)

    let again = try await peer.nextAttach()
    #expect(again["after"] == nil)
    // The fresh history shows whether it did run.
    try peer.history(head: ran ? 6 : 5)
    if ran {
        try peer.event(
            6, "request.decided",
            #"{"request":"req_1","revision":1,"answer":{"kind":"option","option":"allow"},"by":"act_phone","command":"\#(command.id)"}"#)
    }
    let reloaded = try await harness.until { $0.attaches == 2 && $0.view.sync == .live }
    #expect(reloaded.notices.map(\.outcome) == (ran ? [] : [nil]))
    peer.drop()
    #expect(try await peer.read() == nil)
}

@Test("RIG-EVT-005: an unknown outcome stays whatever is asked or shown next", .timeLimit(.minutes(1)))
func unknownOutlivesLaterRequests() async throws {
    var harness = Harness()
    var peer = try await harness.connection()
    _ = try await peer.welcome()
    try peer.history()
    let live = try await harness.until { $0.view.sync == .live && $0.view.allows(decide) }
    await harness.client.send(allow, on: live.view)
    let first = try await sent(&peer)
    // Accepted, and the events up to there do not show it.
    try peer.write(
        #"{"kind":"result","body":{"session":"ses_1","command":"\#(first.id)","status":"accepted","sequence":5}}"#)
    let unknown = try await harness.until { $0.outcomeUnknown }

    #expect(await harness.client.send(.submit(text: "go"), on: unknown.view))
    let asked = try await harness.until { $0.sending }
    #expect(asked.outcomeUnknown)
    let second = try await sent(&peer)
    try peer.write(
        #"{"kind":"result","body":{"session":"ses_1","command":"\#(second.id)","status":"rejected","reason":"busy","sequence":5}}"#)
    let rejected = try await harness.until { $0.notices.count == 2 }
    #expect(rejected.notices.map(\.outcome) == [nil, .rejected(.busy)])
    #expect(!rejected.sending)

    try peer.event(
        6, "request.decided",
        #"{"request":"req_1","revision":1,"answer":{"kind":"option","option":"allow"},"by":"act_phone","command":"\#(first.id)"}"#)
    let later = try await harness.until { $0.view.cursor?.sequence == 6 }
    #expect(later.notices == rejected.notices)
}

@Test(
    "RIG-CMD-001: another device's ID, or other content under it, is not taken for this message",
    .timeLimit(.minutes(1)))
func sameIDForSomethingElse() async throws {
    var harness = Harness()
    var peer = try await harness.connection()
    _ = try await peer.welcome()
    try peer.history()
    let live = try await harness.until { $0.view.sync == .live && $0.view.allows(.submit) }
    #expect(await harness.client.send(.submit(text: "go"), on: live.view))
    let command = try await sent(&peer)
    try peer.event(
        6, "item.added",
        #"{"item":"i","kind":"user_message","text":"go","by":"act_other","command":"\#(command.id)"}"#)
    try peer.event(
        7, "item.added",
        #"{"item":"j","kind":"user_message","text":"stop","by":"act_phone","command":"\#(command.id)"}"#)
    let shown = try await harness.until { $0.view.cursor?.sequence == 7 }
    #expect(shown.sending && shown.notices.isEmpty)
    try peer.write(
        #"{"kind":"result","body":{"session":"ses_1","command":"\#(command.id)","status":"refused","reason":"id_reused"}}"#)
    let refused = try await harness.until { !$0.notices.isEmpty }
    #expect(refused.notices.map(\.outcome) == [.refused(Reason(rawValue: "id_reused"))])
    peer.drop()
    #expect(try await peer.read() == nil)
}

@Test("RIG-CMD-001, RIG-REN-001: only a queued message is acknowledged", .timeLimit(.minutes(1)))
func onlyQueuedIsAcknowledged() async throws {
    var harness = Harness()
    var peer = try await harness.connection()
    _ = try await peer.welcome()
    try peer.history()
    let live = try await harness.until { $0.view.sync == .live && $0.view.allows(.submit) }

    let long = String(repeating: "a", count: FrameLimit.toHost)
    #expect(await !harness.client.send(.submit(text: long), on: live.view))
    _ = try await harness.until { $0.problem == .tooLarge }

    #expect(await harness.client.send(.submit(text: "first"), on: live.view))
    let command = try await sent(&peer)
    // The host is slow, and the view still offers to send.
    let waiting = try await harness.until { $0.sending }
    #expect(waiting.view.allows(.submit))
    #expect(await !harness.client.send(.submit(text: "second"), on: waiting.view))
    peer.drop()
    #expect(try await peer.read() == nil)
    #expect(command.body["body"]?["text"] == .string("first"))
}

@Test("RIG-CMD-001, RIG-AUTH-002: revocation leaves nothing waiting", .timeLimit(.minutes(1)), arguments: [false, true])
func revocationRetiresCommands(onReconnect: Bool) async throws {
    var harness = Harness()
    var peer = try await harness.connection()
    _ = try await peer.welcome()
    try peer.history()
    let live = try await harness.until { $0.view.sync == .live && $0.view.allows(.submit) }
    #expect(await harness.client.send(.submit(text: "go"), on: live.view))
    _ = try await sent(&peer)
    if onReconnect {
        // An ordinary drop keeps it waiting, and it goes again.
        peer.drop()
        let dropped = try await harness.until { $0.view.sync == .closed(.disconnected) }
        #expect(dropped.sending && !dropped.outcomeUnknown)
        peer = try await harness.connection()
        // A revoked device authenticates, then is told in place of a welcome.
        try await peer.challenge()
        _ = try await peer.expect("proof")
        _ = try await peer.expect("hello")
        try peer.write(#"{"kind":"closed","body":{"reason":"revoked"}}"#)
    } else {
        try peer.write(#"{"kind":"closed","body":{"reason":"revoked"}}"#)
    }
    var last = SessionUpdate()
    // The stream ends after revocation.
    while let update = await harness.updates.next() { last = update }
    #expect(last.view.sync == .closed(.revoked))
    #expect(!last.sending && last.outcomeUnknown)
}

@Test("RIG-CMD-001, RIG-AUTH-002: revocation does not doubt what the state shows", .timeLimit(.minutes(1)))
func revocationKeepsEvidence() async throws {
    var harness = Harness()
    var peer = try await harness.connection()
    _ = try await peer.welcome()
    try peer.history()
    let live = try await harness.until { $0.view.sync == .live && $0.view.allows(decide) }
    await harness.client.send(allow, on: live.view)
    let command = try await sent(&peer)
    // The event arrives, and the result never does.
    try peer.event(
        6, "request.decided",
        #"{"request":"req_1","revision":1,"answer":{"kind":"option","option":"allow"},"by":"act_phone","command":"\#(command.id)"}"#)
    try peer.write(#"{"kind":"closed","body":{"reason":"revoked"}}"#)
    var last = SessionUpdate()
    while let update = await harness.updates.next() { last = update }
    #expect(last.view.sync == .closed(.revoked))
    #expect(!last.outcomeUnknown)
}

@Test("RIG-CMD-001, RIG-REN-001: a second tap on Send does not send the message again", .timeLimit(.minutes(1)))
func secondTapSendsOnce() async throws {
    var harness = Harness()
    var peer = try await harness.connection()
    _ = try await peer.welcome()
    try peer.history()
    let seen = try await harness.until { $0.view.sync == .live && $0.view.allows(.submit) }
    let model = await SessionModel(source: harness.client)
    await model.apply(seen)

    // Both taps before the client has taken the first: the screen has not changed.
    let taps = await MainActor.run {
        model.draft = "go"
        return [model.submitDraft(), model.submitDraft()]
    }
    for tap in taps { await tap.value }
    #expect(await model.draft.isEmpty)
    let command = try await sent(&peer)
    #expect(command.body["body"]?["text"] == .string("go"))
    // Nothing else was written.
    peer.drop()
    #expect(try await peer.read() == nil)
}

#if DEBUG
    @Test("RIG-REN-001: in a sample's record a run of updates is one entry and pushes nothing out")
    @MainActor
    func updatesInTheRecord() {
        let model = SessionModel(source: nil, isSample: true)
        model.record("first")
        for _ in 1...300 { model.apply(SessionUpdate()) }
        // Counted, and not yet written: an update changes nothing that is drawn.
        #expect(model.sampleHistory.count == 1)
        model.record("then")
        model.record("last")
        let entries = model.sampleHistory.map { $0.drop { $0 != " " }.dropFirst() }
        #expect(entries == ["first", "update 300", "then", "last"])
    }
#endif

@Test("RIG-CMD-001: notices show unknown outcomes first, and stay until dismissed")
@MainActor
func noticesStayUntilDismissed() {
    func settled(_ id: String, _ outcome: Outcome?) -> Settled {
        let command = Command(
            session: session, incarnation: IncarnationID("inc_1")!, fence: EventID("e2")!, id: CommandID(id)!,
            body: .submit(Submit(text: WireString(id))))
        return Settled(command: command, outcome: outcome)
    }
    let refused = settled("cmd_1", .refused(.busy))
    let older = settled("cmd_2", nil)
    let newer = settled("cmd_3", nil)
    let rejected = settled("cmd_4", .rejected(.busy))
    let model = SessionModel(source: nil)
    model.apply(SessionUpdate(notices: [older, refused, newer, rejected]))
    #expect(model.notices == [newer, older, rejected, refused])
    model.dismiss(older)
    // The client goes on telling all of them.
    model.apply(SessionUpdate(notices: [older, refused, newer, rejected]))
    #expect(model.notices == [newer, rejected, refused])
}

@Test("RIG-REN-001: a message of only white space is not sent", .timeLimit(.minutes(1)))
func blankIsNotSent() async throws {
    var harness = Harness()
    var peer = try await harness.connection()
    _ = try await peer.welcome()
    try peer.history()
    let seen = try await harness.until { $0.view.sync == .live && $0.view.allows(.submit) }
    let model = await SessionModel(source: harness.client)
    await model.apply(seen)

    let blank = " \n\t\u{a0}"
    let sending = await MainActor.run {
        model.draft = blank
        return model.submitDraft()
    }
    await sending.value
    // It stays where it was typed, and nothing was written.
    #expect(await model.draft == blank)
    peer.drop()
    #expect(try await peer.read() == nil)
}

@Test("RIG-EVT-005, RIG-REN-001: a message names what was on screen at the tap", .timeLimit(.minutes(1)))
func submitNamesTheViewOfTheTap() async throws {
    var harness = Harness()
    var peer = try await harness.connection()
    _ = try await peer.welcome()
    try peer.history()
    let seen = try await harness.until { $0.view.sync == .live && $0.view.allows(.submit) }
    let model = await SessionModel(source: harness.client)
    await model.apply(seen)
    // The actor is fenced, and the client knows before the screen does.
    try peer.event(6, "actor.fenced", #"{"actor":"act_phone"}"#)
    let fenced = try await harness.until { $0.view.cursor?.sequence == 6 }
    #expect(fenced.view.allows(.submit))

    // In one turn of the main actor, so the send cannot run before the screen
    // has caught up.
    let sending = await MainActor.run {
        model.draft = "go"
        let sending = model.submitDraft()
        model.apply(fenced)
        return sending
    }
    await sending.value
    try #require(await model.draft == "go")
    _ = try await harness.until { $0.problem == .outOfDate }

    // Sent again from what is shown now, it goes, and the draft with it.
    await model.submitDraft().value
    #expect(await model.draft.isEmpty)
    let command = try await sent(&peer)
    #expect(command.body["body"]?["text"] == .string("go"))
    peer.drop()
    #expect(try await peer.read() == nil)
}
