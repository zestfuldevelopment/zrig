import Foundation
import Testing
import ZrigKit

private let session = SessionID("ses_1")!
private let phone = ActorID("act_phone")!

private func submit(_ text: String) -> CommandBody { .submit(Submit(text: WireString(text))) }

/// A live replica of a session with one actor, at sequence 2.
private func live() throws -> Replica {
    var replica = Replica(session: session)
    let attach = replica.attach().attach
    replica.receive(
        try frame(
            #"{"kind":"attached","body":{"session":"ses_1","attach":\#(attach),"incarnation":"inc_1","head":0,"next":"events"}}"#))
    for (sequence, kind, body) in [
        (1, "session.created", "{}"),
        (2, "actor.admitted", #"{"actor":"act_phone","label":"Phone","can":["submit"]}"#),
    ] {
        replica.receive(
            try frame(
                #"{"kind":"event","body":{"schema":0,"session":"ses_1","cursor":{"incarnation":"inc_1","sequence":\#(sequence)},"id":"e\#(sequence)","at":0,"kind":"\#(kind)","skippable":false,"ends_commit":true,"body":\#(body)}}"#))
    }
    return replica
}

private func reattach(_ replica: inout Replica, next: String, incarnation: String = "inc_1") throws {
    replica.disconnected()
    let attach = replica.attach().attach
    replica.receive(
        try frame(
            #"{"kind":"attached","body":{"session":"ses_1","attach":\#(attach),"incarnation":"\#(incarnation)","head":2,"next":"\#(next)"}}"#))
}

@Test("RIG-CMD-001: a reconnect resends the same command, once, until it is answered")
func resendsSameCommand() throws {
    var replica = try live()
    let id = CommandID("cmd_1")!
    let first = replica.command(for: phone, id: id, body: submit("go"))
    let made = try #require(first)
    let again = replica.command(for: phone, id: id, body: submit("other"))
    #expect(again == nil)
    #expect(replica.resend().isEmpty)
    try reattach(&replica, next: "events")
    #expect(replica.resend() == [made])
    #expect(replica.resend().isEmpty)

    replica.receive(
        try frame(
            #"{"kind":"result","body":{"session":"ses_1","command":"cmd_1","status":"rejected","reason":"busy","sequence":2}}"#))
    #expect(replica.settled() == [Settled(command: made, outcome: .rejected(.busy))])
    #expect(replica.settled().isEmpty)
    #expect(replica.unsettled.isEmpty)
    // The ID is used, also now.
    let reused = replica.command(for: phone, id: id, body: submit("go"))
    #expect(reused == nil)
}

@Test("RIG-CMD-001, RIG-EVT-005: a history that was not confirmed means unknown, and no resend")
func neverResendsAcrossHistories() throws {
    for (next, incarnation) in [("diverged", "inc_1"), ("events", "inc_2")] {
        var replica = try live()
        let command = replica.command(for: phone, id: CommandID("cmd_1")!, body: submit("go"))
        let made = try #require(command)
        try reattach(&replica, next: next, incarnation: incarnation)
        #expect(replica.resend().isEmpty, "\(next) \(incarnation)")
        if replica.sync != .live {
            // Another incarnation: attach from nothing, which names no position.
            try reattach(&replica, next: "events", incarnation: incarnation)
            #expect(replica.resend().isEmpty, "\(next) \(incarnation)")
            for sequence in 1...2 {
                replica.receive(
                    try frame(
                        #"{"kind":"event","body":{"schema":0,"session":"ses_1","cursor":{"incarnation":"\#(incarnation)","sequence":\#(sequence)},"id":"f\#(sequence)","at":0,"kind":"session.restarted","skippable":false,"ends_commit":true,"body":{}}}"#))
            }
        }
        #expect(replica.settled() == [Settled(command: made, outcome: nil)], "\(next) \(incarnation)")
    }
}

@Test("RIG-CMD-001, RIG-REN-001: each outcome in words for a person")
func wordsForAPerson() throws {
    var replica = try live()
    let long = String(repeating: "a", count: 70) + "\nnext"
    func make(_ id: String, _ body: CommandBody) throws -> Command {
        let command = replica.command(for: phone, id: CommandID(id)!, body: body)
        return try #require(command)
    }
    let message = try make("cmd_1", submit("one\r\ntwo"))
    #expect(
        Settled(command: message, outcome: nil).words
            == "Unknown outcome: your message ‹one<U+000D><U+000A>two›.\nCheck before you do it again.")
    #expect(
        Settled(command: message, outcome: .refused(.fenced)).words
            == "Refused, nothing happened: your message ‹one<U+000D><U+000A>two›.\nReason: the session history changed.")
    #expect(
        Settled(command: message, outcome: .rejected(Reason(rawValue: "new\nreason"))).words
            == "Rejected: your message ‹one<U+000D><U+000A>two›.\nReason: ‹new<U+000A>reason›.")
    let clipped = try make("cmd_2", submit(long))
    #expect(Settled(command: clipped, outcome: nil).words.contains("‹\(String(repeating: "a", count: 60))…›"))

    let decide = try make(
        "cmd_3",
        .decide(Decide(request: RequestID("req_1")!, revision: 1, digest: "d", answer: .option(OptionID("a")!))))
    #expect(
        Settled(command: decide, outcome: .rejected(.alreadyDecided)).words
            == "Your answer was not applied: another came first.")
    #expect(
        Settled(command: decide, outcome: nil).words
            == "Unknown outcome: your answer to a request.\nCheck before you do it again.")
    let stop = try make("cmd_4", .interrupt(Interrupt(turn: TurnID("trn_1")!)))
    #expect(
        Settled(command: stop, outcome: .refused(.notPermitted)).words
            == "Refused, nothing happened: your interrupt.\nReason: this device may not do that.")
}

@Test("A command is written as the host reads it")
func commandShape() throws {
    let decide = Command(
        session: SessionID("ses_1")!, incarnation: IncarnationID("inc_1")!, fence: EventID("e2")!,
        id: CommandID("cmd_2")!,
        body: .decide(
            Decide(request: RequestID("req_1")!, revision: 1, digest: "d", answer: .option(OptionID("allow")!))))
    let expected = try json(
        #"""
        {"kind":"command","body":{"schema":0,"session":"ses_1","incarnation":"inc_1","fence":"e2","id":"cmd_2",
        "kind":"decide","body":{"request":"req_1","revision":1,"digest":"d","answer":{"kind":"option","option":"allow"}}}}
        """#)
    #expect(try JSONValue(encoding: ClientFrame.command(decide)) == expected)
}
