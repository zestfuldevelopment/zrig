import Foundation
import Testing
@testable import ZrigKit

// These cover what the shared fixtures do not yet.

private func event(
    _ sequence: Int, kind: String, body: String, id: String? = nil, skippable: Bool = false,
    ends: Bool = true, incarnation: String = "inc_1", at: Int = 1
) throws -> HostFrame {
    try frame(
        """
        {"kind":"event","body":{"schema":0,"session":"ses_1","ends_commit":\(ends),
        "cursor":{"incarnation":"\(incarnation)","sequence":\(sequence)},"id":"\(id ?? "e\(sequence)")",
        "at":\(at),"kind":"\(kind)","skippable":\(skippable),"body":\(try withDigest(body))}}
        """)
}

private let phone = ActorID("act_phone")!
private let request = RequestID("req_1")!

/// Attaches, and answers with the number of that attach.
private func attach(
    _ replica: inout Replica, head: Int, next: String = "events", incarnation: String = "inc_1"
) throws -> Delivery {
    let number = replica.attach().attach
    return replica.receive(try attached(number, head: head, next: next, incarnation: incarnation))
}

private func attached(
    _ number: UInt64, head: Int, next: String = "events", incarnation: String = "inc_1"
) throws -> HostFrame {
    try frame(
        #"{"kind":"attached","body":{"session":"ses_1","attach":\#(number),"incarnation":"\#(incarnation)","head":\#(head),"next":"\#(next)"}}"#)
}

/// The position the next attach would name.
private func position(_ replica: Replica) -> Position? {
    var copy = replica
    return copy.attach().after
}

/// A live replica with one pending approval that the phone may answer.
private func waitingForApproval(text: String = "Run this", sandbox: String? = nil) throws -> Replica {
    var replica = Replica(session: SessionID("ses_1")!)
    _ = try attach(&replica, head: 6)
    replica.receive(try event(1, kind: "session.created", body: "{}"))
    replica.receive(
        try event(
            2, kind: "actor.admitted",
            body: #"{"actor":"act_phone","label":"Phone","can":["submit","decide","interrupt"]}"#))
    replica.receive(try event(3, kind: "run.starting", body: #"{"run":1,"label":"r"}"#))
    replica.receive(
        try event(
            4, kind: "run.ready",
            body: #"{"run":1,"capabilities":{"interrupt":"supported"}\#(sandbox.map { #","sandbox":"\#($0)""# } ?? "")}"#))
    replica.receive(
        try event(5, kind: "item.added", body: #"{"item":"itm_1","kind":"agent_message","text":"\#(text)"}"#))
    replica.receive(
        try event(
            6, kind: "request.opened",
            body: #"""
                {"request":"req_1","revision":1,"digest":"d","ask":{"kind":"approval",
                "operation":{"kind":"command","command":"rm -r build"},
                "access":"no_marker",
                "options":[{"id":"allow","label":"Allow","effect":"allow","scope":"once","ends_turn":false}]}}
                """#))
    return replica
}

@Test("RIG-REN-002: approval-like text produces no approval action")
func textIsNotAControl() throws {
    var replica = Replica(session: SessionID("ses_1")!)
    _ = try attach(&replica, head: 3)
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
        {"schema":0,"session":"ses_1","cursor":{"incarnation":"inc_1","sequence":1,"shard":2},"id":"e1","at":1,
        "kind":"later.thing","body":{"a":[1,{"b":true}]},"later":{"c":-1},"skippable":true}
        """#)
    let event = try Event(source)
    guard case .object(var expected) = source else { throw CancellationError() }
    expected["ends_commit"] = .bool(false)
    #expect(try JSONValue(encoding: event) == .object(expected))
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
    #expect(position(replica) == nil)
}

@Test("RIG-EVT-001: an event from another incarnation forces a fresh attach")
func otherIncarnation() throws {
    var replica = try waitingForApproval()
    replica.receive(try event(7, kind: "session.restarted", body: "{}", incarnation: "inc_2"))
    #expect(replica.sync == .resync(.incarnation))
    #expect(position(replica) == nil)
}

@Test("A dropped connection keeps the state, disables actions and resumes after the last event")
func dropAndResume() throws {
    var replica = try waitingForApproval()
    replica.disconnected()
    #expect(replica.state.requests.count == 1)
    #expect(replica.controls(for: phone).actions.isEmpty)
    #expect(position(replica)?.cursor.sequence == 6)
    #expect(position(replica)?.event == EventID("e6"))
    _ = try attach(&replica, head: 7)
    #expect(replica.sync == .catchingUp(head: 7))
    replica.receive(try event(7, kind: "session.restarted", body: "{}", skippable: true))
    #expect(replica.sync == .live)
}

@Test("A diverged attach waits for the snapshot and takes it whole")
func divergedSnapshot() throws {
    var replica = try waitingForApproval()
    _ = try attach(&replica, head: 2, next: "diverged", incarnation: "inc_2")
    #expect(replica.controls(for: phone).actions.isEmpty)
    let ignored = replica.receive(try event(3, kind: "session.restarted", body: "{}", incarnation: "inc_2"))
    #expect(ignored == .ignored)
    replica.receive(
        try frame(
            #"""
            {"kind":"snapshot","body":{"schema":0,"session":"ses_1","attach":2,
            "cursor":{"incarnation":"inc_2","sequence":3},"event":"e3",
            "state":{"actors":[],"turns":[],"items":[],"requests":[],"unsupported":[]}}}
            """#))
    #expect(replica.sync == .live)
    #expect(replica.state.items.isEmpty)
    #expect(replica.cursor?.incarnation == IncarnationID("inc_2"))
}

@Test("RIG-CMD-002: the history counts every attach that does not confirm the position")
func historyIsCounted() throws {
    var replica = try waitingForApproval()
    let first = replica.history
    replica.disconnected()
    _ = try attach(&replica, head: 6)
    #expect(replica.history == first)
    // The same incarnation, and a position the host does not have.
    replica.disconnected()
    _ = try attach(&replica, head: 6, next: "diverged")
    #expect(replica.history == first + 1)
}

@Test(
    "RIG-CMD-002, RIG-AUTH-003: however a position goes unconfirmed, it is counted and nothing is offered",
    arguments: [("diverged", true), ("events", false), ("snapshot", false)])
func unconfirmedCountsAndOffersNothing(next: String, named: Bool) throws {
    var replica = try waitingForApproval()
    let before = replica.history
    // After a frame it cannot read, the replica names no position.
    if !named { replica.unreadable() }
    replica.disconnected()
    // A longer history than the one it had.
    _ = try attach(&replica, head: 9, next: next)
    #expect(replica.history == before + 1)
    // The state is not current yet, whether or not the old one still shows.
    #expect(replica.controls(for: phone).actions.isEmpty)
}

@Test(
    "RIG-CMD-002, RIG-AUTH-003: a load that is closed or cut off leaves the old state shown and never takes it for current",
    arguments: ["host_stopping", "too_slow", "protocol_error", nil])
func loadThatDoesNotFinish(reason: String?) throws {
    var replica = try waitingForApproval()
    let before = replica.history
    replica.disconnected()
    // Another history: its state is still to come.
    _ = try attach(&replica, head: 9, next: "diverged")
    if let reason {
        replica.receive(try frame(#"{"kind":"closed","body":{"reason":"\#(reason)"}}"#))
    } else {
        replica.disconnected()
    }
    #expect(!replica.state.requests.isEmpty)
    #expect(replica.controls(for: phone).actions.isEmpty)
    // What is on the screen belongs to the history that is gone, so it is never
    // named as a position, and whatever comes next is counted again.
    #expect(position(replica) == nil)
    _ = try attach(&replica, head: 9)
    #expect(replica.history == before + 2)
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
        {"kind":"snapshot","body":{"schema":\#(schema),"session":"ses_1","attach":1,
        "cursor":{"incarnation":"\#(incarnation)","sequence":\#(sequence)},"event":"x",
        "state":{"actors":[],"turns":[],"items":[],"requests":[],"unsupported":[]}}}
        """#)
}

@Test("RIG-EVT-001: a conflict survives a disconnect until a new start is accepted")
func conflictNeedsFreshRecovery() throws {
    var replica = try waitingForApproval()
    replica.receive(try event(6, kind: "later.thing", body: "{}", id: "other"))
    replica.disconnected()
    #expect(replica.sync == .closed(.disconnected))
    #expect(position(replica) == nil)
    _ = try attach(&replica, head: 2)
    #expect(replica.sync == .catchingUp(head: 2))
    replica.receive(try event(1, kind: "session.created", body: "{}"))
    replica.disconnected()
    // Part of the new history, which the host may continue from.
    #expect(position(replica)?.cursor.sequence == 1)
    _ = try attach(&replica, head: 2)
    replica.receive(try event(2, kind: "session.restarted", body: "{}"))
    #expect(replica.sync == .live)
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
    for (head, incarnation) in [(2, "inc_1"), (9, "inc_2")] {
        var replica = try waitingForApproval()
        replica.disconnected()
        let delivery = try attach(&replica, head: head, incarnation: incarnation)
        #expect(delivery == .stopped)
        #expect(position(replica) == nil)
    }
}

@Test("RIG-EVT-001: only the answer to the latest attach counts")
func lateAttachReply() throws {
    var replica = try waitingForApproval()
    replica.disconnected()
    let first = replica.attach().attach
    let second = replica.attach().attach
    replica.receive(try attached(first, head: 9))
    #expect(replica.sync == .closed(.disconnected))
    replica.receive(try attached(second, head: 6))
    #expect(replica.sync == .live)
}

@Test("RIG-EVT-001: nothing of a commit shows before its last event")
func wholeCommits() throws {
    var replica = try waitingForApproval()
    let held = replica.receive(
        try event(7, kind: "item.added", body: #"{"item":"a","kind":"notice","text":"a"}"#, ends: false))
    #expect(held == .held)
    #expect(replica.state.items.count == 1)
    #expect(replica.sync == .catchingUp(head: 7))
    #expect(replica.controls(for: phone).actions.isEmpty)
    #expect(position(replica)?.cursor.sequence == 6)
    let applied = replica.receive(
        try event(8, kind: "item.added", body: #"{"item":"b","kind":"notice","text":"b"}"#))
    #expect(applied == .applied(2))
    #expect(replica.state.items.count == 3)
    #expect(replica.sync == .live)
}

@Test("RIG-AUTH-002: an interrupt or the end of the turn or run withdraws the request")
func endingsWithdraw() throws {
    let turn = try event(7, kind: "turn.started", body: #"{"turn":"t","run":1}"#)
    let request = #"""
        {"request":"req_2","revision":1,"turn":"t","digest":"d","ask":{"kind":"approval",
        "operation":{"kind":"command","command":"ls"},"access":"no_marker",
        "options":[{"id":"allow","label":"Allow","effect":"allow","scope":"once","ends_turn":false}]}}
        """#
    let decide = SessionAction.decide(RequestID("req_2")!, revision: 1)
    for (kind, body, reason) in [
        ("turn.ended", #"{"turn":"t","outcome":"completed"}"#, WithdrawReason.turnEnded),
        ("interrupt.requested", #"{"turn":"t","by":"act_phone","command":"c"}"#, .interrupted),
        ("run.ended", #"{"run":1,"reason":"exited"}"#, .runEnded),
    ] {
        var replica = try waitingForApproval()
        replica.receive(turn)
        replica.receive(try event(8, kind: "request.opened", body: request))
        #expect(replica.checkpoint(for: phone).allows(decide))
        replica.receive(try event(9, kind: kind, body: body))
        #expect(replica.state.requests.last?.reason == reason)
        #expect(!replica.checkpoint(for: phone).allows(decide))
    }
}

@Test("RIG-CMD-002: a request counts only while a run is live")
func requestWithoutARun() throws {
    var replica = try waitingForApproval()
    replica.receive(try event(7, kind: "run.ended", body: #"{"run":1,"reason":"exited"}"#))
    replica.receive(
        try event(
            8, kind: "request.opened",
            body: #"""
                {"request":"req_2","revision":1,"digest":"d","ask":{"kind":"approval",
                "operation":{"kind":"command","command":"ls"},"access":"no_marker","options":[]}}
                """#))
    #expect(replica.state.requests.map(\.id) == [request])
    #expect(replica.state.unsupported.map(\.kind) == ["request.opened"])
}

@Test("RIG-AUTH-002: a request opened after an interrupt cannot be approved")
func requestAfterInterrupt() throws {
    var replica = try waitingForApproval()
    replica.receive(try event(7, kind: "turn.started", body: #"{"turn":"t","run":1}"#))
    replica.receive(
        try event(8, kind: "interrupt.requested", body: #"{"turn":"t","by":"act_phone","command":"c"}"#))
    replica.receive(
        try event(
            9, kind: "request.opened",
            body: #"""
                {"request":"req_2","revision":1,"turn":"t","digest":"d","ask":{"kind":"approval",
                "operation":{"kind":"command","command":"ls"},"access":"no_marker",
                "options":[{"id":"allow","label":"Allow","effect":"allow","scope":"once","ends_turn":false}]}}
                """#))
    let decide = SessionAction.decide(RequestID("req_2")!, revision: 1)
    #expect(replica.controls(for: phone).blocked.first { $0.action == decide }?.reason == .interrupted)
}

@Test(
    "A request that widens access, or may, is blocked as expands_access",
    arguments: [#""access":"expands","#, #""access":"probed_case","#, ""])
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
                "operation":{"kind":"command","command":"ls"},"access":"no_marker",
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
        {"kind":"approval","operation":{"kind":"command","command":"ls"},"access":"no_marker","options":[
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
        "01", #""\uD800""#, "{} x", "[1,]", "null", #"{"a":[null]}"#, "-0",
        String(repeating: "[", count: 65) + String(repeating: "]", count: 65),
    ])
func strictRefuses(text: String) {
    #expect(throws: StrictJSON.Invalid.self) { try json(text) }
}

@Test("Host JSON keeps what it accepts")
func strictAccepts() throws {
    let value = try json(#"{"big":9007199254740991,"low":-9007199254740991,"s":"\uD83D\uDE00\n"}"#)
    #expect(value["big"] == .integer(9_007_199_254_740_991))
    #expect(value["s"] == .string("\u{1F600}\n"))
    _ = try json(String(repeating: "[", count: 64) + String(repeating: "]", count: 64))
}

@Test("Option values that differ only in spelling stay distinct")
func wireStrings() {
    #expect(WireString("\u{e9}") != WireString("e\u{301}"))
    #expect(Set([WireString("\u{212B}"), WireString("\u{C5}")]).count == 2)
    #expect(CloseReason(rawValue: "\u{212A}") != CloseReason(rawValue: "K"))
}

@Test("RIG-REN-001: a tool waits while a pending request names it, until its turn ends")
func toolStates() throws {
    var replica = try waitingForApproval()
    func state() throws -> ToolState {
        replica.state.toolState(try #require(replica.state.items.first { $0.kind == .tool }))
    }
    replica.receive(try event(7, kind: "turn.started", body: #"{"turn":"t","run":1}"#))
    replica.receive(
        try event(
            8, kind: "item.added",
            body: #"{"item":"itm_9","turn":"t","kind":"tool","text":"","operation":{"kind":"command","command":"ls"}}"#))
    #expect(try state() == .running)
    replica.receive(
        try event(
            9, kind: "request.opened",
            body: #"""
                {"request":"req_2","revision":1,"turn":"t","item":"itm_9","digest":"d","ask":{"kind":"approval",
                "operation":{"kind":"command","command":"ls"},"access":"no_marker",
                "options":[{"id":"allow","label":"Allow","effect":"allow","scope":"once","ends_turn":false}]}}
                """#))
    #expect(try state() == .waitingForApproval)
    replica.receive(try event(10, kind: "turn.ended", body: #"{"turn":"t","outcome":"interrupted"}"#))
    #expect(try state() == .stillRunningTurnEnded)
    let turn = try #require(TurnID("t"))
    #expect(replica.state.toolsMayRun(in: turn))
    replica.receive(
        try event(
            11, kind: "item.ended", body: #"{"item":"itm_9","outcome":"cancelled","stopped_by":"time_limit"}"#))
    #expect(try state() == .ended(.cancelled))
    #expect(replica.state.items.last?.stoppedBy == .timeLimit)
    #expect(!replica.state.toolsMayRun(in: turn))
}

@Test("RIG-CMD-003: a device not let to interrupt is not offered it")
func interruptNeedsTheRight() throws {
    for (can, offered) in [(#""submit","decide""#, false), (#""submit","decide","interrupt""#, true)] {
        var replica = Replica(session: SessionID("ses_1")!)
        _ = try attach(&replica, head: 5)
        replica.receive(try event(1, kind: "session.created", body: "{}"))
        replica.receive(
            try event(
                2, kind: "actor.admitted", body: #"{"actor":"act_phone","label":"Phone","can":[\#(can)]}"#))
        replica.receive(try event(3, kind: "run.starting", body: #"{"run":1,"label":"r"}"#))
        replica.receive(
            try event(4, kind: "run.ready", body: #"{"run":1,"capabilities":{"interrupt":"supported"}}"#))
        replica.receive(try event(5, kind: "turn.started", body: #"{"turn":"t","run":1}"#))
        #expect(replica.checkpoint(for: phone).controls.actions.contains(.interrupt(TurnID("t")!)) == offered)
    }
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

@Test(
    "RIG-AUTH-003: a basis for access counts only under the sandbox it was judged by",
    arguments: [
        ("probed_case", "active", true), ("probed_case", nil, false), ("probed_case", "inactive", false),
        ("no_marker", nil, true), ("no_marker", "inactive", false),
        ("no_sandbox", "inactive", true), ("no_sandbox", nil, false), ("no_sandbox", "active", false),
        ("never_sandboxed", "active", true), ("expands", "active", false),
    ] as [(String, String?, Bool)])
func accessFitsSandbox(access: String, sandbox: String?, counts: Bool) throws {
    var replica = try waitingForApproval(sandbox: sandbox)
    replica.receive(
        try event(
            7, kind: "request.opened",
            body: #"""
                {"request":"req_2","revision":1,"digest":"d","ask":{"kind":"approval",
                "operation":{"kind":"command","command":"ls"},"access":"\#(access)",
                "options":[{"id":"allow","label":"Allow","effect":"allow","scope":"once","ends_turn":false}]}}
                """#))
    guard case .approval(let approval) = replica.state.requests.last?.ask else { throw CancellationError() }
    #expect(approval.staysWithin(replica.state.run) == counts)
    #expect(replica.checkpoint(for: phone).allows(.decide(RequestID("req_2")!, revision: 1)) == counts)
}

@Test(
    "RIG-AUTH-003: a reason about access that is new to this app leaves only the denial",
    arguments: [("harmless", true, true), ("harmless", false, false), ("expands", true, false)])
func newAccess(access: String, canDeny: Bool, open: Bool) throws {
    var replica = try waitingForApproval(sandbox: "active")
    let deny = #",{"id":"deny","label":"Deny","effect":"deny","scope":"once","ends_turn":false}"#
    let ask = #"""
        {"kind":"approval","operation":{"kind":"command","command":"ls"},"access":"\#(access)",
        "options":[{"id":"allow","label":"Allow","effect":"allow","scope":"once","ends_turn":false}\#(canDeny ? deny : "")]}
        """#
    let digest = try json(ask).digest.text
    let body = #"{"request":"req_2","revision":1,"digest":"\#(digest)","ask":\#(ask)}"#
    replica.receive(try event(7, kind: "request.opened", body: body))
    guard case .approval(let approval) = replica.state.requests.last?.ask else { throw CancellationError() }
    #expect(approval.options.map(approval.offers) == (canDeny ? [false, true] : [false]))
    let decide = SessionAction.decide(RequestID("req_2")!, revision: 1)
    let controls = replica.controls(for: phone)
    #expect(controls.actions.contains(decide) == open)
    #expect(controls.blocked.contains { $0.action == decide && $0.reason == .expandsAccess } != open)
}

@Test("RIG-EVT-005: a command names the fence of the state it was made from")
func commandNamesTheFence() throws {
    var replica = try waitingForApproval()
    let body = CommandBody.submit(Submit(text: "go"))
    // A new ID each time: none is good for a second command (RIG-CMD-001).
    func fence(of id: String) -> EventID? {
        replica.command(for: phone, id: CommandID(id)!, body: body)?.fence
    }
    #expect(fence(of: "cmd_1") == EventID("e2"))
    replica.receive(try event(7, kind: "actor.fenced", body: #"{"actor":"act_phone"}"#))
    #expect(fence(of: "cmd_1") == nil)
    #expect(fence(of: "cmd_2") == EventID("e7"))
    // New rights leave the fence as it is.
    replica.receive(
        try event(8, kind: "actor.admitted", body: #"{"actor":"act_phone","label":"Phone","can":["submit"]}"#))
    #expect(fence(of: "cmd_3") == EventID("e7"))
    replica.disconnected()
    #expect(fence(of: "cmd_4") == nil)
}

@Test("RIG-EVT-002: what is kept to compare later frames with has a limit")
func keptForComparisonIsBounded() throws {
    var replica = Replica(session: SessionID("ses_1")!)
    _ = try attach(&replica, head: 1)
    func restarted(_ sequence: Int) throws -> HostFrame {
        try event(sequence, kind: "session.restarted", body: "{}")
    }
    func result(_ sequence: Int) throws -> HostFrame {
        try frame(
            #"{"kind":"result","body":{"session":"ses_1","command":"c","status":"accepted","sequence":\#(sequence)}}"#)
    }
    let last = 3 * 256
    for sequence in stride(from: 1, to: last, by: 3) {
        // One event is applied and one is held until a snapshot covers both.
        replica.receive(try restarted(sequence))
        replica.receive(try restarted(sequence + 2))
        #expect(replica.kept.held == 1)
        replica.receive(
            try frame(
                #"""
                {"kind":"snapshot","body":{"schema":0,"session":"ses_1","attach":1,
                "cursor":{"incarnation":"inc_1","sequence":\#(sequence + 2)},"event":"e\#(sequence + 2)",
                "state":{"actors":[],"turns":[],"items":[],"requests":[],"unsupported":[]}}}
                """#))
        #expect(replica.kept.held == 0)
        #expect(replica.kept.events <= 256 && replica.kept.ends <= 256)
    }
    for sequence in 1...last { replica.receive(try result(sequence)) }
    #expect(replica.kept.ends == 256)
    for sequence in (last + 1)...(last + 9) {
        replica.receive(try result(sequence))
        replica.receive(try restarted(sequence))
        #expect(replica.kept.events == 256 && replica.kept.ends == 256)
    }
    #expect(replica.sync == .live)

    // What was held before an attach only serves to compare. Here every attach
    // finds other events held.
    for round in 1...3 {
        let head = last + 9 + 9000 * round
        for back in 0..<1024 { replica.receive(try restarted(head - back)) }
        #expect(replica.kept.held == 1024)
        _ = try attach(&replica, head: head)
        #expect(replica.kept.held == 0)
        #expect(replica.kept.events == 256 + 1024)
    }
}

/// What the host does next, or what it does when the client attaches.
private enum Step {
    case event(sequence: Int, id: String, at: Int, ends: Bool)
    /// It ends at this sequence, where the event has this ID.
    case snapshot(Int, String)
    /// It names this sequence as the end of a commit.
    case result(Int)
    /// The client attaches, after losing the connection if `dropped`, and gets
    /// this answer with this head.
    case attach(String, head: Int, dropped: Bool)

    /// What it says about one sequence: the ID of the event there, the event, and
    /// whether a commit ends there.
    var says: (sequence: Int, id: String?, at: Int?, ends: Bool) {
        switch self {
        case .event(let sequence, let id, let at, let ends): (sequence, id, at, ends)
        case .snapshot(let sequence, let id): (sequence, id, nil, true)
        case .result(let sequence), .attach(_, let sequence, _): (sequence, nil, nil, true)
        }
    }

    func contradicts(_ other: Step) -> Bool {
        let (one, two) = (says, other.says)
        let same = one.sequence == two.sequence
        if let a = one.id, let b = two.id, (a == b) != same { return true }
        // Two events differ by their time, their ID or their end.
        if same, let a = one.at, let b = two.at, a != b || one.id != two.id || one.ends != two.ends {
            return true
        }
        return same && one.ends != two.ends
    }

    var isAttach: Bool {
        if case .attach = self { true } else { false }
    }
}

/// Mirrors `every_contradiction_is_found_and_nothing_else` in
/// crates/zrig-core/tests/replica.rs.
@Test("RIG-EVT-002: the replica stops at every contradiction and never without one")
func everyContradictionIsFound() throws {
    let steps: [(String, Step)] = [
        ("e1", .event(sequence: 1, id: "e1", at: 1, ends: true)),
        ("e2", .event(sequence: 2, id: "e2", at: 1, ends: false)),
        ("e1 at another time", .event(sequence: 1, id: "e1", at: 99, ends: true)),
        ("e2 at another time", .event(sequence: 2, id: "e2", at: 99, ends: false)),
        ("e1 without an end", .event(sequence: 1, id: "e1", at: 1, ends: false)),
        ("e2 with an end", .event(sequence: 2, id: "e2", at: 1, ends: true)),
        ("another event at 1", .event(sequence: 1, id: "x", at: 1, ends: true)),
        ("the ID of e1 at 2", .event(sequence: 2, id: "e1", at: 1, ends: false)),
        ("an event at 0", .event(sequence: 0, id: "e0", at: 1, ends: true)),
        ("snapshot at 1", .snapshot(1, "e1")),
        ("snapshot at 2", .snapshot(2, "e2")),
        ("snapshot at 2 with the ID of e1", .snapshot(2, "e1")),
        ("result at 0", .result(0)),
        ("result at 1", .result(1)),
        ("result at 2", .result(2)),
        ("attach, events, head 1", .attach("events", head: 1, dropped: false)),
        ("reconnect, events, head 2", .attach("events", head: 2, dropped: true)),
        ("reconnect, snapshot, head 1", .attach("snapshot", head: 1, dropped: true)),
        ("attach, snapshot, head 2", .attach("snapshot", head: 2, dropped: false)),
        ("attach, diverged, head 1", .attach("diverged", head: 1, dropped: false)),
        ("reconnect, diverged, head 2", .attach("diverged", head: 2, dropped: true)),
    ]
    let contradicts = steps.map { one in steps.map { one.1.contradicts($0.1) } }
    // Frames are read once. Only the ones with an attach number are made as they go.
    let frames: [HostFrame?] = try steps.map { _, step in
        switch step {
        case .event(let sequence, let id, let at, let ends):
            let body =
                id == "e2" || sequence == 2
                ? (kind: "item.added", body: #"{"item":"i","kind":"notice","text":"a"}"#)
                : (kind: "session.created", body: "{}")
            return try event(sequence, kind: body.kind, body: body.body, id: id, ends: ends, at: at)
        case .result(let sequence):
            return try frame(
                #"{"kind":"result","body":{"session":"ses_1","command":"c","status":"accepted","sequence":\#(sequence)}}"#)
        case .snapshot, .attach:
            return nil
        }
    }

    // Each path is a list of steps. What was said in the history that the replica
    // follows starts at `since`. Its state comes from there once it is `based`.
    var open = [(replica: Replica(session: SessionID("ses_1")!), path: [Int](), since: 0, based: false)]
    var wrong: [String] = []
    while let (before, path, beforeSince, beforeBased) = open.popLast() {
        for (index, (_, step)) in steps.enumerated() {
            // Nothing counts until an attach is answered.
            if path.isEmpty && !step.isAttach { continue }
            var (replica, since, based) = (before, beforeSince, beforeBased)
            var namedWrongly = false
            switch step {
            case .event, .result:
                replica.receive(try #require(frames[index]))
            case .snapshot(let sequence, let id):
                let number = path.filter { steps[$0].1.isAttach }.count
                replica.receive(
                    try frame(
                        #"""
                        {"kind":"snapshot","body":{"schema":0,"session":"ses_1","attach":\#(number),
                        "cursor":{"incarnation":"inc_1","sequence":\#(sequence)},"event":"\#(id)",
                        "state":{"actors":[],"turns":[],"items":[],"requests":[],"unsupported":[]}}}
                        """#))
            case .attach(let next, let head, let dropped):
                if dropped { replica.disconnected() }
                let attach = replica.attach()
                namedWrongly = attach.after != nil && !based
                if attach.after == nil || next == "diverged" {
                    since = path.count
                    based = next == "events"
                }
                replica.receive(try attached(attach.attach, head: head, next: next))
            }

            let said = path.dropFirst(since)
            let head = said.map { steps[$0].1.says.sequence }.max()
            var isBounded = step.isAttach
            if case .snapshot = step { isBounded = true }
            let older = isBounded && head.map { step.says.sequence < $0 } == true
            // The first event has sequence 1.
            let nowhere = step.says.sequence == 0
            let expected = older || nowhere || said.contains { contradicts[index][$0] }
            var stopped = false
            if case .resync = replica.sync { stopped = true }
            let here = Int(replica.cursor?.sequence ?? 0)
            let behind = here < max(head ?? 0, step.says.sequence)
            let longer = path + [index]
            if case .snapshot = step { based = true }
            if stopped != expected || namedWrongly || replica.sync == .live && behind {
                wrong.append("\(longer.map { steps[$0].0 }): \(replica.sync)")
            } else if !stopped && longer.count < 5 {
                open.append((replica, longer, since, based))
            }
        }
    }
    let shortest = wrong.sorted { $0.count < $1.count }.prefix(10).joined(separator: "\n")
    #expect(wrong.isEmpty, "\(wrong.count) wrong, such as:\n\(shortest)")
}

@Test("RIG-AUTH-003, RIG-REN-001: a refusal names an unchecked version, quoted, short and on one line")
func refusalWithNoBasis() {
    func said(_ version: WireString?, on host: WireString, tested: [RunProvider.Tested] = []) -> String {
        noBasisRefusal(provider: RunProvider(version: version, host: host, tested: tested))
    }
    let cannot = "cannot tell whether this would widen access"
    #expect(noBasisRefusal(provider: nil) == "Refused: zrig \(cannot)")
    #expect(said("1.2", on: "linux", tested: [.init(version: "1.2", host: "linux")]) == "Refused: zrig \(cannot)")
    #expect(said(nil, on: "linux") == "Refused: zrig does not know the provider's version, and \(cannot)")
    let long = WireString(String(repeating: "9", count: 40))
    #expect(
        said(long, on: "linux")
            == "Refused: zrig has not checked version ‹\(String(repeating: "9", count: 24))…› on ‹linux›, and \(cannot)")
    #expect(
        said("1\nAllow once", on: "li\r\nnux")
            == "Refused: zrig has not checked version ‹1<U+000A>Allow once› on ‹li<U+000D><U+000A>nux›, and \(cannot)")
}
