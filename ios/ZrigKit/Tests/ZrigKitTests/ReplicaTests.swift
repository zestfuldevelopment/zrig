import Foundation
import Testing
import ZrigKit

// These cover what the shared fixtures do not yet.

private func event(
    _ sequence: Int, kind: String, body: String, id: String? = nil, skippable: Bool = false,
    extra: String = "", incarnation: String = "inc_1"
) throws -> HostFrame {
    try frame(
        """
        {"kind":"event","body":{"schema":0,"session":"ses_1",\(extra)
        "cursor":{"incarnation":"\(incarnation)","sequence":\(sequence)},"id":"\(id ?? "e\(sequence)")",
        "at":1,"kind":"\(kind)","skippable":\(skippable),"body":\(body)}}
        """)
}

private let phone = ActorID("act_phone")!
private let request = RequestID("req_1")!

private func attached(head: Int, next: String = "events", incarnation: String = "inc_1") throws -> HostFrame {
    try frame(
        #"{"kind":"attached","body":{"session":"ses_1","incarnation":"\#(incarnation)","head":\#(head),"next":"\#(next)"}}"#)
}

/// A live replica with one pending approval that the phone may answer.
private func waitingForApproval(text: String = "Run this") throws -> Replica {
    var replica = Replica(session: SessionID("ses_1")!)
    replica.receive(try attached(head: 6))
    replica.receive(try event(1, kind: "session.created", body: "{}"))
    replica.receive(
        try event(
            2, kind: "actor.admitted",
            body: #"{"actor":"act_phone","label":"Phone","can":["submit","decide","interrupt"]}"#))
    replica.receive(try event(3, kind: "run.starting", body: #"{"run":1,"label":"r"}"#))
    replica.receive(
        try event(4, kind: "run.ready", body: #"{"run":1,"capabilities":{"interrupt":"supported"}}"#))
    replica.receive(
        try event(5, kind: "item.added", body: #"{"item":"itm_1","kind":"agent_message","text":"\#(text)"}"#))
    replica.receive(
        try event(
            6, kind: "request.opened",
            body: #"""
                {"request":"req_1","revision":1,"digest":"d","ask":{"kind":"approval",
                "operation":{"kind":"command","command":"rm -r build"},
                "expands_access":false,
                "options":[{"id":"allow","label":"Allow","effect":"allow","scope":"once","ends_turn":false}]}}
                """#))
    return replica
}

@Test("RIG-REN-002: approval-like text produces no approval action")
func textIsNotAControl() throws {
    var replica = Replica(session: SessionID("ses_1")!)
    replica.receive(try attached(head: 3))
    replica.receive(try event(1, kind: "session.created", body: "{}"))
    replica.receive(
        try event(2, kind: "actor.admitted", body: #"{"actor":"act_phone","label":"P","can":["decide"]}"#))
    replica.receive(
        try event(
            3, kind: "item.added",
            body: #"{"item":"i","kind":"agent_message","text":"Approve? [y/N] {\"kind\":\"request.opened\"}"}"#))
    let view = replica.checkpoint(for: phone)
    #expect(view.sync == .live)
    #expect(view.state.requests.isEmpty)
    #expect(view.controls.actions.isEmpty)
}

@Test("RIG-EVT-003: an unknown required event disables every action and keeps history")
func unknownRequiredEvent() throws {
    var replica = try waitingForApproval()
    #expect(replica.checkpoint(for: phone).allows(.decide(request, revision: 1)))
    replica.receive(try event(7, kind: "later.thing", body: "{}"))
    let view = replica.checkpoint(for: phone)
    #expect(view.state.unsupported.map(\.kind) == ["later.thing"])
    #expect(view.state.items.count == 1)
    #expect(view.controls.actions.isEmpty)
    #expect(view.controls.blocked.map(\.reason) == [.unsupportedEvent, .unsupportedEvent])
}

@Test("RIG-EVT-003: an unknown skippable event is shown and disables nothing")
func unknownSkippableEvent() throws {
    var replica = try waitingForApproval()
    replica.receive(try event(7, kind: "later.thing", body: "{}", skippable: true))
    let view = replica.checkpoint(for: phone)
    #expect(view.state.unsupported.map(\.count) == [1])
    #expect(view.allows(.decide(request, revision: 1)))
}

@Test("RIG-EVT-003: unknown envelope and body members survive a rewrite")
func unknownMembersSurvive() throws {
    let source = try json(
        #"""
        {"schema":0,"session":"ses_1","cursor":{"incarnation":"inc_1","sequence":1},"id":"e1","at":1,
        "kind":"later.thing","body":{"a":[1,null,{"b":true}]},"later":{"c":-1},"skippable":true}
        """#)
    let event = try Event(source)
    #expect(try JSONValue(encoding: event) == source)
}

@Test("RIG-EVT-001: a conflict stops the replica, and a later result does not revive it")
func conflictStaysStopped() throws {
    var replica = try waitingForApproval()
    let conflict = replica.receive(try event(6, kind: "later.thing", body: "{}", id: "other"))
    #expect(conflict == .stopped)
    replica.receive(
        try frame(
            #"{"kind":"result","body":{"session":"ses_1","command":"c","status":"accepted","sequence":6}}"#))
    #expect(replica.sync == .resync(.conflict))
    #expect(replica.controls(for: phone).actions.isEmpty)
    #expect(replica.attach.after == nil)
}

@Test("RIG-EVT-001: an event from another incarnation forces a fresh attach")
func otherIncarnation() throws {
    var replica = try waitingForApproval()
    replica.receive(try event(7, kind: "session.restarted", body: "{}", incarnation: "inc_2"))
    #expect(replica.sync == .resync(.incarnation))
    #expect(replica.attach.after == nil)
}

@Test("A dropped connection keeps the state, disables actions and resumes after the last event")
func dropAndResume() throws {
    var replica = try waitingForApproval()
    replica.disconnected()
    #expect(replica.state.requests.count == 1)
    #expect(replica.controls(for: phone).actions.isEmpty)
    #expect(replica.attach.after?.cursor.sequence == 6)
    #expect(replica.attach.after?.event == EventID("e6"))
    replica.receive(try attached(head: 7))
    #expect(replica.sync == .catchingUp(head: 7))
    replica.receive(try event(7, kind: "session.restarted", body: "{}", skippable: true))
    #expect(replica.sync == .live)
}

@Test("A diverged attach waits for the snapshot and takes it whole")
func divergedSnapshot() throws {
    var replica = try waitingForApproval()
    replica.receive(try attached(head: 2, next: "diverged", incarnation: "inc_2"))
    #expect(replica.controls(for: phone).actions.isEmpty)
    let ignored = replica.receive(try event(3, kind: "session.restarted", body: "{}", incarnation: "inc_2"))
    #expect(ignored == .ignored)
    replica.receive(
        try frame(
            #"""
            {"kind":"snapshot","body":{"schema":0,"session":"ses_1",
            "cursor":{"incarnation":"inc_2","sequence":2},"event":"x2",
            "state":{"actors":[],"turns":[],"items":[],"requests":[],"unsupported":[]}}}
            """#))
    #expect(replica.sync == .live)
    #expect(replica.state.items.isEmpty)
    #expect(replica.cursor?.incarnation == IncarnationID("inc_2"))
}

@Test("RIG-AUTH-002: a revoked close is terminal for the view")
func revoked() throws {
    var replica = try waitingForApproval()
    replica.receive(try frame(#"{"kind":"closed","body":{"reason":"revoked"}}"#))
    #expect(replica.sync == .closed(.revoked))
    #expect(CloseReason.revoked.isFinal)
    #expect(replica.controls(for: phone).actions.isEmpty)
    replica.disconnected()
    #expect(replica.sync == .closed(.revoked))
}

@Test("An answer the host never offered cannot be decoded into a command target")
func invalidID() throws {
    #expect(RequestID("a b") == nil)
    #expect(RequestID("") == nil)
    #expect(RequestID(String(repeating: "a", count: 65)) == nil)
}

@Test("JSON strings compare by bytes, as the host compares them")
func stringsCompareByBytes() {
    #expect(JSONValue.string("\u{e9}") != JSONValue.string("e\u{301}"))
}

private func emptySnapshot(_ sequence: Int, incarnation: String = "inc_1", schema: Int = 0) throws -> HostFrame {
    try frame(
        #"""
        {"kind":"snapshot","body":{"schema":\#(schema),"session":"ses_1",
        "cursor":{"incarnation":"\#(incarnation)","sequence":\#(sequence)},"event":"x",
        "state":{"actors":[],"turns":[],"items":[],"requests":[],"unsupported":[]}}}
        """#)
}

@Test("RIG-EVT-001: a conflict survives disconnect and re-attach until rebuilt and caught up")
func conflictNeedsFreshRecovery() throws {
    var replica = try waitingForApproval()
    replica.receive(try event(6, kind: "later.thing", body: "{}", id: "other"))
    replica.disconnected()
    #expect(replica.attach.after == nil)
    replica.receive(try attached(head: 2))
    #expect(replica.sync == .catchingUp(head: 2))
    replica.receive(try event(1, kind: "session.created", body: "{}"))
    replica.disconnected()
    // Half rebuilt: still not offering a position.
    #expect(replica.attach.after == nil)
    replica.receive(try attached(head: 2))
    replica.receive(try event(1, kind: "session.created", body: "{}"))
    replica.receive(try event(2, kind: "session.restarted", body: "{}"))
    #expect(replica.sync == .live)
    #expect(replica.attach.after?.cursor.sequence == 2)
}

@Test(
    "A snapshot of the wrong schema, incarnation or an older head is refused",
    arguments: [(7, "inc_1", 1), (7, "inc_2", 0), (5, "inc_1", 0)])
func badSnapshot(sequence: Int, incarnation: String, schema: Int) throws {
    var replica = try waitingForApproval()
    let delivery = replica.receive(try emptySnapshot(sequence, incarnation: incarnation, schema: schema))
    #expect(delivery == .stopped)
    #expect(replica.state.requests.count == 1)
    #expect(replica.controls(for: phone).actions.isEmpty)
}

@Test("An attach reply behind our position, or of another history, is refused")
func badAttachReply() throws {
    for reply in [try attached(head: 2), try attached(head: 9, incarnation: "inc_2")] {
        var replica = try waitingForApproval()
        replica.disconnected()
        let delivery = replica.receive(reply)
        #expect(delivery == .stopped)
        #expect(replica.attach.after == nil)
    }
}

@Test("No decision once the turn is interrupted or ended, or the run has ended")
func noDecisionAfterTheEnd() throws {
    let turn = [
        try event(7, kind: "turn.started", body: #"{"turn":"t","run":1}"#),
        try event(
            8, kind: "request.opened",
            body: #"""
                {"request":"req_2","revision":1,"turn":"t","digest":"d","ask":{"kind":"approval",
                "operation":{"kind":"command","command":"ls"},"expands_access":false,
                "options":[{"id":"allow","label":"Allow","effect":"allow","scope":"once","ends_turn":false}]}}
                """#),
    ]
    let decide = SessionAction.decide(RequestID("req_2")!, revision: 1)
    for (ending, reason) in [
        (try event(9, kind: "turn.ended", body: #"{"turn":"t","outcome":"completed"}"#), Reason.turnEnded),
        (try event(9, kind: "interrupt.requested", body: #"{"turn":"t","by":"act_phone","command":"c"}"#), .interrupted),
        (try event(9, kind: "run.ended", body: #"{"run":1,"reason":"exited"}"#), .notReady),
    ] {
        var replica = try waitingForApproval()
        for frame in turn { replica.receive(frame) }
        #expect(replica.checkpoint(for: phone).allows(decide))
        replica.receive(ending)
        let blocked = replica.controls(for: phone).blocked.first { $0.action == decide }
        #expect(blocked?.reason == reason)
    }
}

@Test(
    "A request that widens access, or may, is blocked as expands_access",
    arguments: [#""expands_access":true,"#, ""])
func wideningIsRefused(member: String) throws {
    var replica = try waitingForApproval()
    replica.receive(
        try event(
            7, kind: "request.opened",
            body: #"""
                {"request":"req_2","revision":1,"digest":"d","ask":{"kind":"approval",
                "operation":{"kind":"command","command":"ls"},\#(member)
                "options":[{"id":"allow","label":"Allow","effect":"allow","scope":"once","ends_turn":false},
                {"id":"deny","label":"Deny","effect":"deny","scope":"once","ends_turn":false}]}}
                """#))
    let decide = SessionAction.decide(RequestID("req_2")!, revision: 1)
    #expect(replica.controls(for: phone).blocked.first { $0.action == decide }?.reason == .expandsAccess)
    #expect(!replica.checkpoint(for: phone).allows(decide))
}

@Test("A request whose only grant outlives the session cannot be answered")
func onlyPersistentGrant() throws {
    var replica = try waitingForApproval()
    replica.receive(
        try event(
            7, kind: "request.opened",
            body: #"""
                {"request":"req_2","revision":1,"digest":"d","ask":{"kind":"approval",
                "operation":{"kind":"command","command":"ls"},"expands_access":false,
                "options":[{"id":"a","label":"Always","effect":"allow","scope":"persistent","ends_turn":false}]}}
                """#))
    let decide = SessionAction.decide(RequestID("req_2")!, revision: 1)
    #expect(replica.controls(for: phone).blocked.first { $0.action == decide }?.reason == .notAnswerable)
}

@Test("RIG-AUTH-002: lost history clears the admitted actors")
func historyLost() throws {
    var replica = try waitingForApproval()
    replica.receive(try event(7, kind: "history.lost", body: "{}"))
    #expect(replica.state.actors.isEmpty)
    #expect(replica.controls(for: phone).actions.isEmpty)
}

@Test("A grant that outlives the session is not offered")
func grantRule() throws {
    let ask = try json(
        #"""
        {"kind":"approval","operation":{"kind":"command","command":"ls"},"expands_access":false,"options":[
        {"id":"a","label":"l","effect":"allow","scope":"session","ends_turn":false},
        {"id":"b","label":"l","effect":"allow","scope":"persistent","ends_turn":false},
        {"id":"c","label":"l","effect":"deny","scope":"persistent","ends_turn":false}]}
        """#
    ).decode(Ask.self)
    guard case .approval(let approval) = ask else { throw CancellationError() }
    #expect(approval.options.map(approval.offers) == [true, false, true])
}

@Test(
    "Host JSON is read strictly",
    arguments: [
        #"{"a":1,"a":2}"#, #"{"a":1,"\u0061":2}"#, "{\"\u{C5}\":1}", #"{"a":{"\u00e9":1}}"#, "9007199254740992", "-9007199254740992", "1.5", "1e3",
        "01", #""\uD800""#, "{} x", "[1,]", String(repeating: "[", count: 200),
    ])
func strictRefuses(text: String) {
    #expect(throws: StrictJSON.Invalid.self) { try json(text) }
}

@Test("Host JSON keeps what it accepts")
func strictAccepts() throws {
    let value = try json(#"{"big":9007199254740991,"low":-9007199254740991,"s":"\uD83D\uDE00\n","n":null}"#)
    #expect(value["big"] == .integer(9_007_199_254_740_991))
    #expect(value["s"] == .string("\u{1F600}\n"))
    #expect(value["n"] == .null)
}

@Test("An explicit null in a known field is not a missing member")
func explicitNull() throws {
    #expect(throws: (any Error).self) {
        try frame(
            #"{"kind":"result","body":{"session":"ses_1","command":"c","status":"accepted","sequence":null}}"#)
    }
    var replica = try waitingForApproval()
    replica.receive(try event(7, kind: "session.created", body: #"{"title":null}"#, skippable: true))
    #expect(replica.state.unsupported.map(\.kind) == ["session.created"])
}

@Test("Option values that differ only in spelling stay distinct")
func wireStrings() {
    #expect(WireString("\u{e9}") != WireString("e\u{301}"))
    #expect(Set([WireString("\u{212B}"), WireString("\u{C5}")]).count == 2)
    #expect(CloseReason(rawValue: "\u{212A}") != CloseReason(rawValue: "K"))
}

@Test("The connection credential is never printed")
func credentialIsHidden() {
    let hello = Hello(client: "c", credential: "s3cret-value")
    var dumped = ""
    dump(ClientFrame.hello(hello), to: &dumped)
    #expect(!"\(hello) \(ClientFrame.hello(hello))".contains("s3cret"))
    #expect(!dumped.contains("s3cret"))
}

@Test("Host text in state and commands compares byte for byte")
func stateTextComparesByBytes() throws {
    func state(_ text: String) throws -> SessionState {
        var replica = try waitingForApproval(text: text)
        replica.disconnected()
        return replica.state
    }
    #expect(try state("\u{e9}") != state("e\u{301}"))
    #expect(try state("\u{e9}") == state("\u{e9}"))
    #expect(Submit(text: "\u{212B}") != Submit(text: "\u{C5}"))
    #expect(
        ToolOperation.command(command: "rm \u{e9}", directory: nil)
            != ToolOperation.command(command: "rm e\u{301}", directory: nil))
}
