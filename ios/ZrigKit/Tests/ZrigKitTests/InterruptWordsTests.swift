import Foundation
import Testing
@testable import ZrigKit

private typealias Said = (kind: String, body: String)

/// A turn that runs, and then these events. `can` is what this phone may do, and `known`
/// what the run says about its provider.
private func view(
    _ more: [Said], can: String = #""interrupt""#, live: Bool = true, known: String = #""interrupt":"supported""#
) throws -> Checkpoint {
    let events: [Said] =
        [
            ("session.created", "{}"),
            ("actor.admitted", #"{"actor":"act_phone","label":"Phone","can":[\#(can)]}"#),
            ("actor.admitted", #"{"actor":"act_desk","label":"Terminal","can":["interrupt"]}"#),
            ("run.starting", #"{"run":1,"label":"r"}"#),
            ("run.ready", #"{"run":1,"capabilities":{\#(known)}}"#),
            ("turn.started", #"{"turn":"t","run":1}"#),
        ] + more
    var replica = Replica(session: SessionID("ses_1")!)
    let attach = replica.attach().attach
    replica.receive(
        try frame(
            #"{"kind":"attached","body":{"session":"ses_1","attach":\#(attach),"incarnation":"inc_1","head":\#(events.count),"next":"events"}}"#))
    for (sequence, event) in zip(1..., events) {
        replica.receive(
            try frame(
                #"{"kind":"event","body":{"schema":0,"session":"ses_1","cursor":{"incarnation":"inc_1","sequence":\#(sequence)},"id":"e\#(sequence)","at":1,"kind":"\#(event.kind)","skippable":false,"ends_commit":true,"body":\#(event.body)}}"#))
    }
    try #require(replica.checkpoint(for: ActorID("act_phone")!).sync == .live)
    if !live { replica.disconnected() }
    return replica.checkpoint(for: ActorID("act_phone")!)
}

/// Someone presses Stop, and this becomes of it.
private func stop(_ number: Int = 1, _ status: String? = nil, detail: String? = nil, late: Bool = false) -> [Said] {
    var events: [Said] = [
        ("interrupt.requested", #"{"turn":"t","by":"act_desk","command":"c\#(number)"}"#),
        ("dispatch.intended", #"{"dispatch":"d\#(number)","command":"c\#(number)","run":1,"target":{"turn":"t"}}"#),
    ]
    if let status {
        let why = detail.map { #","detail":"\#($0)""# } ?? ""
        events.append(
            ("dispatch.updated", #"{"dispatch":"d\#(number)","target":{"turn":"t"},"status":"\#(status)"\#(why)}"#))
    }
    if late { events.append(("interrupt.delayed", #"{"turn":"t","dispatch":"d\#(number)"}"#)) }
    return events
}

private let tool: Said = (
    "item.added", #"{"item":"i","turn":"t","kind":"tool","text":"","operation":{"kind":"command","command":"ls"}}"#
)

private func ended(_ outcome: String) -> Said { ("turn.ended", #"{"turn":"t","outcome":"\#(outcome)"}"#) }

private let endIt =
    "If zrig started this host, you can end it on the computer with zrig stop. Commands that are running may go on."

@Test("RIG-CMD-003, RIG-REN-001: while the turn has not ended, no answer to a Stop reads as if it had")
func stopWhileTheTurnRuns() throws {
    let unknown = "It is not known whether the provider got the interrupt."
    // What it says now, what it says of a connection that is gone, and whether a person can do something.
    let cases: [([Said], String, String, Bool)] = [
        (stop(), "Interrupt requested. The turn has not ended.", "Interrupt requested. The turn had not ended.", false),
        (
            stop(1, "sent"), "Interrupt sent, not confirmed. The turn has not ended.",
            "Interrupt sent, not confirmed. The turn had not ended.", false
        ),
        (
            stop(1, "closed"), "Interrupt closed by the provider, not confirmed. The turn has not ended.",
            "Interrupt closed by the provider, not confirmed. The turn had not ended.", false
        ),
        (
            stop(1, "acknowledged"), "Interrupt acknowledged. The turn has not ended.",
            "Interrupt acknowledged. The turn had not ended.", false
        ),
        (
            stop(1, "refused"), "Interrupt refused. The turn has not ended.",
            "Interrupt refused. The turn had not ended.", true
        ),
        (
            stop(1, "unresolved"), "Interrupt unresolved. The turn has not ended.",
            "Interrupt unresolved. The turn had not ended.", true
        ),
        (
            stop(late: true), "The turn is still running. The provider has not acknowledged the interrupt.",
            "The turn was still running. The provider had not acknowledged the interrupt.", true
        ),
        (
            stop(1, "sent", late: true), "The turn is still running. The provider has not acknowledged the interrupt.",
            "The turn was still running. The provider had not acknowledged the interrupt.", true
        ),
        (
            stop(1, "acknowledged", late: true),
            "The turn is still running. The provider acknowledged the interrupt, but has not ended the turn.",
            "The turn was still running. The provider acknowledged the interrupt, but had not ended the turn.", true
        ),
        // It took long, and then the provider refused it.
        (
            stop(late: true)
                + [("dispatch.updated", #"{"dispatch":"d1","target":{"turn":"t"},"status":"refused"}"#)],
            "Interrupt refused. The turn has not ended.",
            "Interrupt refused. The turn had not ended.", true
        ),
        (
            stop(1, "unresolved", late: true), "The turn is still running. \(unknown)",
            "The turn was still running. \(unknown)", true
        ),
    ]
    for (events, now, then, helps) in cases {
        let live = try #require(try view(events).interruptWords)
        #expect(live.status == now)
        #expect(live.wayOut == (helps ? "You can try again. \(endIt)" : nil), "\(now)")
        #expect(live.refusal == nil, "\(now)")
        // It is said whether a tool runs or not, and before any tool.
        #expect(try view([tool] + events).interruptWords == live)
        let last = try #require(try view(events, live: false).interruptWords)
        #expect(last == InterruptWords(status: then, refusal: nil, wayOut: nil))
    }
}

@Test("RIG-CMD-003, RIG-PRV-004: a Stop that nobody has checked is offered as an attempt, and says so")
func stopThatNobodyHasChecked() throws {
    let note = "zrig has not checked whether this provider version stops"
    let only = StopButton(label: "Try to stop", note: nil)
    for known in ["", #""interrupt":"unknown""#, #""interrupt":"a_new_word""#] {
        #expect(try view([], known: known).stopButton == StopButton(label: "Try to stop", note: note), "\(known)")
        // There is nothing to press, but what it would be stays the same.
        for events in [stop(), [ended("completed")]] {
            #expect(try view(events, known: known).stopButton == only, "\(known)")
        }
        #expect(try view([], can: #""submit""#, known: known).stopButton == only)
        #expect(try view([], live: false, known: known).stopButton == only)
        // It can be tried again, and nobody has checked it since.
        #expect(try view(stop(late: true), known: known).stopButton.note == note)
        // What comes of it reads as on every other version.
        #expect(try view(stop(1, "sent"), known: known).interruptWords == view(stop(1, "sent")).interruptWords)
    }
    let checked = StopButton(label: "Stop", note: nil)
    #expect(try view([]).stopButton == checked)
    let not = try view([], known: #""interrupt":"unsupported""#)
    #expect(not.stopButton == checked)
    #expect(!not.allows(.interrupt(TurnID("t")!)))
    // Nobody knows yet what the next run can do.
    let next: [Said] = [
        ended("lost"), ("run.ended", #"{"run":1,"reason":"exited"}"#), ("run.starting", #"{"run":2,"label":"r"}"#),
    ]
    let starting = try view(next, known: "")
    #expect(starting.state.run?.status == .starting && starting.state.unsupported.isEmpty)
    #expect(starting.stopButton == checked)
}

@Test("RIG-REN-001: only the last attempt counts, and a view offers only what it may do")
func stopAgain() throws {
    let again = try view(stop(1, "acknowledged", late: true) + stop(2)).interruptWords
    #expect(again == InterruptWords(status: "Interrupt requested. The turn has not ended.", refusal: nil, wayOut: nil))
    // A late word about the first attempt does not change that.
    let late = try view(stop(1, "sent") + stop(2, "refused") + [("interrupt.delayed", #"{"turn":"t","dispatch":"d1"}"#)])
    #expect(late.interruptWords?.status == "Interrupt refused. The turn has not ended.")

    let watching = try view(stop(1, "sent", late: true), can: #""submit""#)
    #expect(watching.interruptWords?.wayOut == endIt)
    #expect(try view([]).interruptWords == nil)
    let next: Said = ("turn.started", #"{"turn":"t2","run":1}"#)
    #expect(try view(stop(1, "acknowledged") + [ended("interrupted"), next]).interruptWords == nil)
}

@Test("RIG-REN-001: the reason for a refusal is kept apart from our words")
func refusedStop() throws {
    let why = WireString("zrig stopped it.")
    let refused = stop(1, "refused", detail: "zrig stopped it.")
    #expect(try view(refused).interruptWords?.refusal == why)
    #expect(try view(refused, live: false).interruptWords?.refusal == why)
    let after = try view(refused + [ended("interrupted")]).interruptWords
    #expect(after == InterruptWords(status: "Interrupt refused", refusal: why, wayOut: nil))
    // Said of something else, it is no refusal.
    #expect(try view(stop(1, "acknowledged", detail: "ok")).interruptWords?.refusal == nil)
}

@Test("RIG-CMD-003, RIG-REN-001: a turn that has ended warns while one of its tools may run")
func stopAfterTheTurn() throws {
    let done: Said = ("item.ended", #"{"item":"i","outcome":"cancelled"}"#)
    for (status, words) in [
        ("sent", "Interrupt sent, not confirmed"), ("acknowledged", "Interrupt acknowledged"),
        ("unresolved", "Interrupt unresolved"),
    ] {
        for outcome in ["interrupted", "failed"] {
            let events = stop(1, status, late: true)
            let over = try view([tool] + events + [done, ended(outcome)])
            #expect(over.interruptWords == InterruptWords(status: words, refusal: nil, wayOut: nil))
            let open = [tool] + events + [ended(outcome)]
            #expect(try view(open).interruptWords?.status == "\(words). Tools may still be running.")
            let then = try view(open, live: false).interruptWords
            #expect(then?.status == "\(words). Tools might still have been running.")
            #expect(then?.wayOut == nil)
        }
        // Which of the two came first is not known.
        let completed = try view([tool] + stop(1, status) + [ended("completed")]).interruptWords
        #expect(completed == InterruptWords(status: "The turn completed anyway", refusal: nil, wayOut: nil))
    }
}

@Test("RIG-REN-001: a request that a Stop withdrew does not say that the turn has stopped")
func withdrawnByAStop() {
    #expect(Reason.interrupted.words == "someone asked to stop the turn")
}
