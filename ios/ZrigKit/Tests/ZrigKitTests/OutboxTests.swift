import Foundation
import Testing
import ZrigKit

private func command(_ id: String, incarnation: String = "inc_1") -> Command {
    Command(
        session: SessionID("ses_1")!, incarnation: IncarnationID(incarnation)!, id: CommandID(id)!,
        body: .submit(Submit(text: WireString(id))))
}

private func attached(_ next: String, incarnation: String = "inc_1") throws -> Attached {
    guard
        case .attached(let attached) = try frame(
            #"{"kind":"attached","body":{"session":"ses_1","attach":1,"incarnation":"\#(incarnation)","head":1,"next":"\#(next)"}}"#)
    else { throw CancellationError() }
    return attached
}

@Test("RIG-CMD-001: a reconnect resends the same command until it is answered")
func resendsSameCommand() throws {
    var outbox = Outbox()
    let added = outbox.add(command("cmd_1"))
    let again = outbox.add(command("cmd_1", incarnation: "inc_9"))
    #expect(added)
    #expect(!again)
    let first = outbox.attached(try attached("events"))
    #expect(first.resend == [command("cmd_1")])
    #expect(first.unknown.isEmpty)

    guard
        case .result(let result) = try frame(
            #"{"kind":"result","body":{"session":"ses_1","command":"cmd_1","status":"accepted","sequence":1}}"#)
    else { return }
    let resolved = outbox.resolve(result)
    let twice = outbox.resolve(result)
    #expect(resolved == command("cmd_1"))
    #expect(twice == nil)
    #expect(outbox.pending.isEmpty)
}

@Test("RIG-CMD-001: a diverged or new incarnation reports unknown and never resends")
func neverResendsAcrossHistories() throws {
    for attach in [try attached("diverged"), try attached("events", incarnation: "inc_2")] {
        var outbox = Outbox()
        outbox.add(command("cmd_1"))
        let result = outbox.attached(attach)
        #expect(result.resend.isEmpty)
        #expect(result.unknown == [command("cmd_1")])
        #expect(outbox.pending.isEmpty)
    }
}

@Test("A command is written as the host reads it")
func commandShape() throws {
    let decide = Command(
        session: SessionID("ses_1")!, incarnation: IncarnationID("inc_1")!, id: CommandID("cmd_2")!,
        body: .decide(
            Decide(request: RequestID("req_1")!, revision: 1, digest: "d", answer: .option(OptionID("allow")!))))
    let expected = try json(
        #"""
        {"kind":"command","body":{"schema":0,"session":"ses_1","incarnation":"inc_1","id":"cmd_2",
        "kind":"decide","body":{"request":"req_1","revision":1,"digest":"d","answer":{"kind":"option","option":"allow"}}}}
        """#)
    #expect(try JSONValue(encoding: ClientFrame.command(decide)) == expected)
}
