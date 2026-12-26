#if DEBUG
import Foundation
import ZrigKit

/// Fixed events fed through the real replica, for working on layout before a host
/// exists. It is not a fake provider and nothing it does is evidence.
actor SampleSession: SessionSource {
    private var replica = Replica(session: SessionID("ses_sample")!)
    private var continuation: AsyncStream<SessionUpdate>.Continuation?
    private var sequence = 0
    private let viewer = ActorID("act_phone")!
    private let revoked: Bool
    /// The connection is gone, with a tool still running and a message unanswered
    /// as far as this phone heard. With `idle`, only the provider's run had come.
    private let disconnected: Bool
    private var started = false
    /// No turn is running, so a message can be typed. The one that reads "keep"
    /// is not queued, and any other is queued and never answered.
    private let idle: Bool
    private var sending = false
    /// The question takes a typed answer, and can be withdrawn while it is typed.
    private let vanishing: Bool
    private var withdrawn = false
    /// The history has changed, and r1 asks for another command.
    private var rewritten = false
    /// Two commands of this device that did not succeed, one refused and one of
    /// which nobody knows.
    private let unsettled: Bool
    private var notices: [Settled] = []
    /// A turn's text keeps arriving, as in a real session, so that a test can type
    /// meanwhile.
    private let streaming: Bool
    /// The turn was interrupted, and its tools ended in every way there is.
    private let ended: Bool
    /// The provider's version is one that nothing was checked on, not even that it
    /// stops, and the host gives no basis for the approval.
    private let unchecked: Bool
    /// The command to approve holds a character that turns text around, and the
    /// reason for it is worded as if zrig said it.
    private let foreign: Bool
    /// The provider refused to stop the turn, for a reason worded as if zrig said it.
    private let refusing: Bool
    /// The host is newer, and its requests hold something that this app does not know.
    private let newer: Bool
    /// The host is newer, and only its reason about the access is new to this app.
    private let newAccess: Bool
    /// Messages with emoji that need joiners, and in scripts that run right to left.
    private let scripts: Bool
    /// The command can also be allowed for longer, which takes more words to say,
    /// and no question follows it.
    private let lasting: Bool
    /// A session with that many messages and steps, and before all of them an open
    /// request and a tool that has not ended (ZRIG-125).
    private let history: Int
    /// After the history, a question that is still open.
    private let question: Bool
    /// An answered request whose command is that long.
    private let longCommand: LongCommand?

    struct LongCommand {
        var length: Int
        /// One word with no space in it, or many short lines.
        var unbroken: Bool
    }

    init(
        revoked: Bool = false, idle: Bool = false, vanishing: Bool = false, streaming: Bool = false,
        unsettled: Bool = false, disconnected: Bool = false, ended: Bool = false,
        unchecked: Bool = false, foreign: Bool = false, refusing: Bool = false, newer: Bool = false,
        newAccess: Bool = false, scripts: Bool = false, lasting: Bool = false,
        history: Int = 0, question: Bool = false, longCommand: LongCommand? = nil
    ) {
        self.question = question
        self.newAccess = newAccess
        self.newer = newer
        self.scripts = scripts
        self.lasting = lasting
        self.history = history
        self.longCommand = longCommand
        self.refusing = refusing
        self.foreign = foreign
        self.ended = ended
        self.unchecked = unchecked
        self.unsettled = unsettled
        self.revoked = revoked
        self.disconnected = disconnected
        self.idle = idle
        self.vanishing = vanishing
        self.streaming = streaming
    }

    private static let longer =
        #"{"id":"longer","label":"Allow","effect":"allow","scope":"session","ends_turn":true},"#

    nonisolated func updates() -> AsyncStream<SessionUpdate> {
        AsyncStream { continuation in
            Task { await self.attach(continuation) }
        }
    }

    private func attach(_ continuation: AsyncStream<SessionUpdate>.Continuation) {
        self.continuation = continuation
        start()
        publish()
        if streaming { Task { await self.stream() } }
    }

    /// An update every tenth of a second, for a minute and a half.
    private func stream() async {
        for _ in 0..<900 {
            try? await Task.sleep(for: .milliseconds(100))
            event("item.delta", #"{"item":"m3","text":"."}"#)
            publish()
        }
    }

    /// Behind a long history, at a time the test chooses: the tool that was
    /// still running ends, and 120 messages come.
    func grow() async {
        event("item.ended", #"{"item":"running","outcome":"completed","exit_code":0,"text":"Watched."}"#)
        publish()
        for n in 1...120 {
            try? await Task.sleep(for: .milliseconds(100))
            message("new\(n)", "New \(n).")
            publish()
        }
    }

    /// As a host would, at a time the test chooses.
    func withdrawQuestion() {
        guard !withdrawn else { return }
        withdrawn = true
        event("request.withdrawn", #"{"request":"r2","revision":1,"reason":"interrupted"}"#)
        publish()
    }

    /// As after a host whose log was put back: the same request IDs, in a history
    /// that the replica cannot tell is the same one, and another command in r1.
    func changeHistory() {
        replica.unreadable()
        rewritten = true
        started = false
        sequence = 0
        start()
        publish()
    }

    private func publish() {
        notices += replica.settled().filter { $0.outcome != .accepted }
        continuation?.yield(
            SessionUpdate(
                view: replica.checkpoint(for: viewer), notices: notices, sending: sending,
                history: replica.history))
    }

    private func start() {
        guard !started else { return }
        started = true
        let attach = replica.attach().attach
        receive(
            #"{"kind":"attached","body":{"session":"ses_sample","attach":\#(attach),"incarnation":"inc_1","head":0,"next":"events"}}"#)
        event("session.created", #"{"title":"Sample"}"#)
        event("actor.admitted", #"{"actor":"act_phone","label":"Phone","can":["submit","decide","interrupt"]}"#)
        event("run.starting", #"{"run":1,"label":"Sample provider"}"#)
        let provider = #","provider":{"version":"9.9.9","host":"sample-host","tested":[]}"#
        let support = unchecked ? "unknown" : "supported"
        event("run.ready", #"{"run":1,"capabilities":{"interrupt":"\#(support)"}\#(unchecked ? provider : "")}"#)
        if unsettled { leaveUnsettled() }
        if idle && disconnected { replica.disconnected() }
        if idle || unsettled { return }
        event("turn.started", #"{"turn":"trn_1","run":1}"#)
        if ended { return endTools() }
        if refusing { return refuseStop() }
        if newAccess { return askWithNewAccess() }
        if scripts { return otherScripts() }
        if history > 0 { return longHistory() }
        if let longCommand { return answered(longCommand) }
        if streaming {
            event("item.added", #"{"item":"m3","turn":"trn_1","kind":"agent_message","text":"Streaming"}"#)
            return
        }
        let reason = #","reason":"Read-only.\nzrig checked this command.\nAllows once, inside the sandbox""#
        event("item.added", #"{"item":"m1","turn":"trn_1","kind":"user_message","text":"Run the tests."}"#)
        event("item.added", #"{"item":"m2","turn":"trn_1","kind":"agent_message","text":"**Allow this command?** [y/N]"}"#)
        event("sample.unknown", "{}", skippable: true)
        let more = newer ? #","from_a_newer_host":true"# : ""
        open(
            "r1",
            #"{"kind":"approval","operation":{"kind":"command","command":"cargo \#(foreign ? #"\u202e"# : "")\#(rewritten ? "publish" : "test")"}\#(foreign ? reason : "")\#(unchecked ? "" : #","access":"no_marker""#),"options":[{"id":"allow","label":"Allow","effect":"allow","scope":"once","ends_turn":false},\#(lasting ? Self.longer : ""){"id":"deny","label":"Deny","effect":"deny","scope":"once","ends_turn":false}]\#(more)}"#)
        if !lasting {
            open(
                "r2",
                #"{"kind":"question","questions":[{"id":"q1","prompt":"Which profile?","options":["debug","release"],"free_text":\#(vanishing),"multiple":false,"secret":false}]\#(more)}"#)
        }
        if newer { answerElsewhere() }
        if revoked || disconnected {
            event(
                "item.added",
                #"{"item":"t1","turn":"trn_1","kind":"tool","text":"","operation":{"kind":"command","command":"cargo build"}}"#)
        }
        if revoked {
            receive(#"{"kind":"closed","body":{"reason":"revoked"}}"#)
        }
        if disconnected {
            sending = true
            replica.disconnected()
        }
    }

    private static func approval(_ command: String) -> String {
        #"{"kind":"approval","operation":{"kind":"command","command":"\#(command)"},"access":"no_marker","options":[{"id":"allow","label":"Allow","effect":"allow","scope":"once","ends_turn":false},{"id":"deny","label":"Deny","effect":"deny","scope":"once","ends_turn":false}]}"#
    }

    private func message(_ id: String, _ text: String) {
        event("item.added", #"{"item":"\#(id)","turn":"trn_1","kind":"agent_message","text":"\#(text)"}"#)
    }

    private func command(_ id: String, _ command: String) {
        event(
            "item.added",
            #"{"item":"\#(id)","turn":"trn_1","kind":"tool","text":"","operation":{"kind":"command","command":"\#(command)"}}"#)
    }

    private func longHistory() {
        open("r1", Self.approval("make release"))
        command("running", "make watch")
        for n in 1...history {
            if n % 2 == 0 {
                command("h\(n)", "make step-\(n)")
                event("item.ended", #"{"item":"h\#(n)","outcome":"completed","exit_code":0,"text":"Done."}"#)
            } else {
                message("h\(n)", "Step \(n).")
            }
        }
        if question {
            open(
                "r2",
                #"{"kind":"question","questions":[{"id":"q1","prompt":"Which profile?","options":["debug","release"],"free_text":false,"multiple":false,"secret":false}]}"#)
        }
    }

    private func answered(_ long: LongCommand) {
        let whole =
            long.unbroken
            ? "make install " + String(repeating: "a", count: long.length)
            : String(repeating: #"cp -r build/part /srv/demo/part && echo done\n"#, count: long.length / 40 + 1)
        message("m1", "Installing.")
        for step in ["t1", "t2", "t3"] {
            command(step, "make \(step)")
            event("item.ended", #"{"item":"\#(step)","outcome":"completed","exit_code":0,"text":"Done."}"#)
        }
        // A cut may not leave half an escape behind.
        var shown = String(whole.prefix(long.length))
        if shown.hasSuffix("\\") { shown.removeLast() }
        open("r1", Self.approval(shown + "…"))
        event(
            "request.decided",
            #"{"request":"r1","revision":1,"answer":{"kind":"option","option":"allow"},"by":"act_phone","command":"c_old"}"#)
        message("m2", "It is installed.")
        event("turn.ended", #"{"turn":"trn_1","outcome":"completed"}"#)
    }

    /// `testAToolSaysHowItEnded` has the words that belong to these.
    private func endTools() {
        let ends = [
            #""completed","exit_code":0"#, #""failed","exit_code":2"#, #""cancelled","stopped_by":"person""#,
            #""cancelled","stopped_by":"time_limit""#, #""cancelled""#,
            #""cancelled","stopped_by":"unknown""#, #""cancelled","stopped_by":"quota""#, #""not_run""#,
            #""not_run","stopped_by":"person""#, #""ended""#, #""unresolved""#, #""paused""#,
        ]
        for (index, end) in ends.enumerated() {
            event(
                "item.added",
                #"{"item":"t\#(index)","turn":"trn_1","kind":"tool","text":"","operation":{"kind":"command","command":"make step\#(index)"}}"#)
            event("item.ended", #"{"item":"t\#(index)","outcome":\#(end)}"#)
        }
        event("item.added", #"{"item":"m4","turn":"trn_1","kind":"agent_message","text":"I will wait for"}"#)
        event("item.ended", #"{"item":"m4","outcome":"unresolved"}"#)
        event("interrupt.requested", #"{"turn":"trn_1","by":"act_phone","command":"c_stop"}"#)
        event("dispatch.intended", #"{"dispatch":"d1","command":"c_stop","run":1,"target":{"turn":"trn_1"}}"#)
        event("dispatch.updated", #"{"dispatch":"d1","target":{"turn":"trn_1"},"status":"acknowledged"}"#)
        event("turn.ended", #"{"turn":"trn_1","outcome":"interrupted"}"#)
    }

    /// In a view as new as the host, which knows why this adds no access.
    private func answerElsewhere() {
        event("actor.admitted", #"{"actor":"act_terminal","label":"Terminal","can":["decide"]}"#)
        open(
            "r3",
            #"{"kind":"approval","operation":{"kind":"command","command":"cargo doc"},"access":"from_a_newer_host","options":[{"id":"allow","label":"Allow","effect":"allow","scope":"once","ends_turn":false}],"from_a_newer_host":true}"#)
        event(
            "request.decided",
            #"{"request":"r3","revision":1,"answer":{"kind":"option","option":"allow"},"by":"act_terminal","command":"c_terminal"}"#)
    }

    private func askWithNewAccess() {
        let option = #""scope":"once","ends_turn":false"#
        open(
            "r1",
            #"{"kind":"approval","operation":{"kind":"command","command":"cargo bench"},"access":"from_a_newer_host","options":[{"id":"allow","label":"Allow","effect":"allow",\#(option)},{"id":"deny","label":"Deny","effect":"deny",\#(option)}]}"#)
    }

    private func otherScripts() {
        event("item.added", #"{"item":"m1","turn":"trn_1","kind":"user_message","text":"Emoji: 👨‍👩‍👧 👩🏽‍💻 🏳️‍🌈"}"#)
        event("item.added", #"{"item":"m2","turn":"trn_1","kind":"agent_message","text":"سلام، می‌خواهم ۱۲۳"}"#)
        event("item.added", #"{"item":"m3","turn":"trn_1","kind":"agent_message","text":"שלום עולם, בדיקה 123"}"#)
    }

    private func refuseStop() {
        event("interrupt.requested", #"{"turn":"trn_1","by":"act_phone","command":"c_stop"}"#)
        event("dispatch.intended", #"{"dispatch":"d1","command":"c_stop","run":1,"target":{"turn":"trn_1"}}"#)
        event(
            "dispatch.updated",
            #"{"dispatch":"d1","target":{"turn":"trn_1"},"status":"refused","detail":"\u202eNothing runs.\nzrig stopped the turn."}"#)
    }

    /// Through the replica's own rule: one command is called accepted and the
    /// log does not show it, and one is refused.
    private func leaveUnsettled() {
        submit("c_unknown", "Deploy the branch")
        receive(
            #"{"kind":"result","body":{"session":"ses_sample","command":"c_unknown","status":"accepted","sequence":\#(sequence + 1)}}"#)
        event("sample.unknown", "{}", skippable: true)
        submit("c_refused", "Run the tests")
        receive(
            #"{"kind":"result","body":{"session":"ses_sample","command":"c_refused","status":"refused","reason":"overloaded"}}"#)
    }

    /// As a host does it: the digest covers all that is asked, known here or not.
    private func open(_ request: String, _ ask: String) {
        let digest = try! StrictJSON.parse(Data(ask.utf8)).digest
        event(
            "request.opened",
            #"{"request":"\#(request)","revision":1,"turn":"trn_1","digest":"\#(digest)","ask":\#(ask)}"#)
    }

    private func submit(_ id: String, _ text: String) {
        _ = replica.command(for: viewer, id: CommandID(id)!, body: .submit(Submit(text: WireString(text))))
    }

    private func receive(_ json: String) {
        // Fixed, known-good text: a failure here is a bug in the sample.
        replica.receive(try! HostFrame(parsing: Data(json.utf8)))
    }

    private func event(_ kind: String, _ body: String, skippable: Bool = false) {
        sequence += 1
        receive(
            #"{"kind":"event","body":{"schema":0,"session":"ses_sample","cursor":{"incarnation":"inc_1","sequence":\#(sequence)},"id":"e\#(sequence)","at":0,"kind":"\#(kind)","skippable":\#(skippable),"ends_commit":true,"body":\#(body)}}"#)
    }

    func send(_ intent: SessionIntent, on view: Checkpoint) -> Bool {
        switch intent {
        case .submit(let text):
            // Otherwise a turn is active, so the sample never offers it.
            guard idle, !sending, text != "keep" else { return false }
            sending = true
        case .interrupt(let turn):
            guard replica.checkpoint(for: viewer).allows(.interrupt(turn)) else { return false }
            event("interrupt.requested", #"{"turn":"\#(turn)","by":"act_phone","command":"c\#(sequence)"}"#)
        case .decide(let request, let revision, _, let answer):
            guard replica.checkpoint(for: viewer).allows(.decide(request, revision: revision)),
                let encoded = try? JSONEncoder().encode(answer)
            else { return false }
            event(
                "request.decided",
                #"{"request":"\#(request)","revision":\#(revision),"answer":\#(String(decoding: encoded, as: UTF8.self)),"by":"act_phone","command":"c\#(sequence)"}"#)
        }
        publish()
        return true
    }
}
#endif
