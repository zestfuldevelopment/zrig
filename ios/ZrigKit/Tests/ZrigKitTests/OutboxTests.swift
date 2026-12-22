import Testing
import ZrigKit

@Test("RIG-CMD-001: a reconnect resends the same command ID until it is answered")
func resendsSameID() {
    var outbox = Outbox<String>()
    let r1 = outbox.add(id: "c1", command: "allow", incarnation: "a")
    #expect(r1)
    let r2 = outbox.add(id: "c1", command: "deny", incarnation: "a")
    #expect(!r2)
    let first = outbox.reconnected(incarnation: "a")
    #expect(first.resend.map(\.id) == ["c1"])
    #expect(first.resend.map(\.command) == ["allow"])
    #expect(first.unknown.isEmpty)
    let r3 = outbox.resolve(id: "c1")
    #expect(r3 == "allow")
    let r4 = outbox.resolve(id: "c1")
    #expect(r4 == nil)
    let r5 = outbox.reconnected(incarnation: "a").resend.isEmpty
    #expect(r5)
}

@Test("RIG-CMD-001: a new incarnation never resends, it reports outcome unknown")
func newIncarnationDoesNotResend() {
    var outbox = Outbox<String>()
    outbox.add(id: "c1", command: "allow", incarnation: "a")
    let result = outbox.reconnected(incarnation: "b")
    #expect(result.resend.isEmpty)
    #expect(result.unknown.map(\.id) == ["c1"])
    #expect(outbox.pending.isEmpty)
}
