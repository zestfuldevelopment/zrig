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
    replica.receive(try attached(head: 4))
    replica.receive(try event(1, kind: "session.created", body: "{}"))
    replica.receive(
        try event(
            2, kind: "actor.admitted",
            body: #"{"actor":"act_phone","label":"Phone","can":["submit","decide","interrupt"]}"#))
    replica.receive(
        try event(3, kind: "item.added", body: #"{"item":"itm_1","kind":"agent_message","text":"\#(text)"}"#))
    replica.receive(
        try event(
            4, kind: "request.opened",
            body: #"""
                {"request":"req_1","revision":1,"digest":"d","ask":{"kind":"approval",
                "operation":{"kind":"command","command":"rm -r build"},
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
    replica.receive(try event(5, kind: "later.thing", body: "{}"))
    let view = replica.checkpoint(for: phone)
    #expect(view.state.unsupported.map(\.kind) == ["later.thing"])
    #expect(view.state.items.count == 1)
    #expect(view.controls.actions.isEmpty)
    #expect(view.controls.blocked.map(\.reason) == [.unsupportedEvent, .unsupportedEvent])
}

@Test("RIG-EVT-003: an unknown skippable event is shown and disables nothing")
func unknownSkippableEvent() throws {
    var replica = try waitingForApproval()
    replica.receive(try event(5, kind: "later.thing", body: "{}", skippable: true))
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
    let event = try source.decode(Event.self)
    #expect(try JSONValue(encoding: event) == source)
}

@Test("RIG-EVT-001: a conflict stops the replica, and a later result does not revive it")
func conflictStaysStopped() throws {
    var replica = try waitingForApproval()
    let conflict = replica.receive(try event(4, kind: "later.thing", body: "{}", id: "other"))
    #expect(conflict == .stopped)
    replica.receive(
        try frame(
            #"{"kind":"result","body":{"session":"ses_1","command":"c","status":"accepted","sequence":4}}"#))
    #expect(replica.sync == .resync(.conflict))
    #expect(replica.controls(for: phone).actions.isEmpty)
    #expect(replica.attach.after == nil)
}

@Test("RIG-EVT-001: an event from another incarnation forces a fresh attach")
func otherIncarnation() throws {
    var replica = try waitingForApproval()
    replica.receive(try event(5, kind: "session.restarted", body: "{}", incarnation: "inc_2"))
    #expect(replica.sync == .resync(.incarnation))
    #expect(replica.attach.after == nil)
}

@Test("A dropped connection keeps the state, disables actions and resumes after the last event")
func dropAndResume() throws {
    var replica = try waitingForApproval()
    replica.disconnected()
    #expect(replica.state.requests.count == 1)
    #expect(replica.controls(for: phone).actions.isEmpty)
    #expect(replica.attach.after?.cursor.sequence == 4)
    #expect(replica.attach.after?.event == EventID("e4"))
    replica.receive(try attached(head: 5))
    #expect(replica.sync == .catchingUp(head: 5))
    replica.receive(try event(5, kind: "session.restarted", body: "{}", skippable: true))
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

@Test("RIG-EVT-001: an unasked snapshot of a shorter new history is live")
func unaskedSnapshot() throws {
    var replica = try waitingForApproval()
    replica.receive(
        try frame(
            #"""
            {"kind":"snapshot","body":{"schema":0,"session":"ses_1",
            "cursor":{"incarnation":"inc_2","sequence":1},"event":"x1",
            "state":{"actors":[],"turns":[],"items":[],"requests":[],"unsupported":[]}}}
            """#))
    #expect(replica.sync == .live)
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
