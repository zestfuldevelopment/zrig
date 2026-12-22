import Testing
import ZrigKit

private struct Event: ReplayEvent {
    var eventID: String
    var cursor: LogCursor
    var body: String

    init(_ sequence: UInt64, id: String? = nil, incarnation: String = "a", body: String = "") {
        eventID = id ?? "e\(sequence)"
        cursor = LogCursor(incarnation: incarnation, sequence: sequence)
        self.body = body
    }
}

private func start(capacity: Int = 4096, at sequence: UInt64 = 0) -> ReplayLog<Event> {
    ReplayLog(cursor: LogCursor(incarnation: "a", sequence: sequence), capacity: capacity)
}

@Test("RIG-EVT-002: 1, 3, 3, 2 applies the same as ordered delivery")
func outOfOrderAndDuplicate() {
    var log = start()
    let r1 = log.receive(Event(1))
    #expect(r1 == .apply([Event(1)]))
    let r2 = log.receive(Event(3))
    #expect(r2 == .gap(after: 1))
    #expect(log.cursor.sequence == 1)
    let r3 = log.receive(Event(3))
    #expect(r3 == .duplicate)
    let r4 = log.receive(Event(2))
    #expect(r4 == .apply([Event(2), Event(3)]))
    #expect(log.cursor.sequence == 3)
}

@Test("RIG-EVT-002: replayed events after a reconnect apply once")
func replayOverlap() {
    var log = start()
    _ = log.receive(Event(1))
    _ = log.receive(Event(2))
    let r5 = log.receive(Event(1))
    #expect(r5 == .duplicate)
    let r6 = log.receive(Event(2))
    #expect(r6 == .duplicate)
    let r7 = log.receive(Event(3))
    #expect(r7 == .apply([Event(3)]))
}

@Test("RIG-EVT-001: a new incarnation forces a resync and changes nothing")
func newIncarnation() {
    var log = start()
    _ = log.receive(Event(1))
    let r8 = log.receive(Event(2, incarnation: "b"))
    #expect(r8 == .resyncRequired(.newIncarnation("b")))
    #expect(log.cursor == LogCursor(incarnation: "a", sequence: 1))
    log.reset(to: LogCursor(incarnation: "b", sequence: 0))
    let r9 = log.receive(Event(1, incarnation: "b"))
    #expect(r9 == .apply([Event(1, incarnation: "b")]))
}

@Test("RIG-EVT-001: one sequence with two contents stops the log")
func sequenceConflict() {
    var log = start()
    _ = log.receive(Event(1, body: "x"))
    let error = IntegrityError.sequenceConflict(sequence: 1)
    let r10 = log.receive(Event(1, body: "y"))
    #expect(r10 == .corrupt(error))
    let r11 = log.receive(Event(2))
    #expect(r11 == .corrupt(error))
}

@Test("RIG-EVT-001: one event ID at two sequences stops the log, held or applied")
func reusedID() {
    var applied = start()
    _ = applied.receive(Event(1, id: "same"))
    let r12 = applied.receive(Event(2, id: "same"))
    #expect(r12 == .corrupt(.eventIDReused(id: "same")))

    var held = start()
    _ = held.receive(Event(5, id: "same"))
    let r13 = held.receive(Event(6, id: "same"))
    #expect(r13 == .corrupt(.eventIDReused(id: "same")))
}

@Test("RIG-EVT-002: events at or before a snapshot cursor are duplicates")
func beforeSnapshot() {
    var log = start(at: 10)
    let r14 = log.receive(Event(4))
    #expect(r14 == .duplicate)
    let r15 = log.receive(Event(11))
    #expect(r15 == .apply([Event(11)]))
}

@Test("RIG-EVT-002: the held buffer is bounded and still fills its gap")
func boundedBuffer() {
    var log = start(capacity: 2)
    _ = log.receive(Event(3))
    _ = log.receive(Event(4))
    let r16 = log.receive(Event(5))
    #expect(r16 == .resyncRequired(.tooFarBehind))
    let r17 = log.receive(Event(1))
    #expect(r17 == .apply([Event(1)]))
    let r18 = log.receive(Event(2))
    #expect(r18 == .apply([Event(2), Event(3), Event(4)]))
}
