// A client's copy of one session: a port of crates/zrig-core/src/replica.rs.

/// How the replica stands relative to the host. Actions are offered only when
/// it is live.
public enum SyncStatus: Equatable, Sendable, Encodable {
    case live
    case catchingUp(head: UInt64)
    /// The events from `missing` on were lost. Attach again.
    case gap(missing: UInt64)
    /// The state cannot be continued. Attach again, which starts from nothing.
    case resync(ResyncReason)
    case closed(CloseReason)

    private enum Keys: String, CodingKey { case status, head, missing, reason }

    public func encode(to encoder: any Encoder) throws {
        var body = encoder.container(keyedBy: Keys.self)
        switch self {
        case .live: try body.encode("live", forKey: .status)
        case .catchingUp(let head):
            try body.encode("catching_up", forKey: .status)
            try body.encode(head, forKey: .head)
        case .gap(let missing):
            try body.encode("gap", forKey: .status)
            try body.encode(missing, forKey: .missing)
        case .resync(let reason):
            try body.encode("resync", forKey: .status)
            try body.encode(reason, forKey: .reason)
        case .closed(let reason):
            try body.encode("closed", forKey: .status)
            try body.encode(reason, forKey: .reason)
        }
    }
}

public enum ResyncReason: String, Error, Sendable, Encodable {
    /// One sequence with two events, or one event ID at two sequences.
    case conflict
    /// Something from another incarnation than the one attached to.
    case incarnation
    /// The host broke the contract in another way. Examples are a snapshot that
    /// goes back, a commit without its end and a frame that cannot be read.
    case invalid
}

/// What happened to one frame.
public enum Delivery: Equatable, Sendable {
    /// The latest attach was answered. `confirmed` says that the host has the
    /// position that the attach named. Only then may unanswered commands be sent
    /// again.
    case attached(confirmed: Bool)
    case applied(Int)
    case duplicate
    case held
    /// Nothing was applied and nothing waits to be. What the frame said may still
    /// count against a later one.
    case ignored
    case stopped
}

/// Everything a view shows, in the form the golden fixtures compare.
public struct Checkpoint: Equatable, Sendable, Encodable {
    public var cursor: Cursor?
    public var sync: SyncStatus
    public var state: SessionState
    public var controls: Controls

    public init(
        cursor: Cursor? = nil, sync: SyncStatus = .closed(.disconnected),
        state: SessionState = SessionState(), controls: Controls = Controls()
    ) {
        self.cursor = cursor
        self.sync = sync
        self.state = state
        self.controls = controls
    }

    /// Views offer only what this allows.
    public func allows(_ action: SessionAction) -> Bool {
        controls.actions.contains(action)
    }

    private enum Keys: String, CodingKey { case cursor, sync, state, actions, blocked }

    public func encode(to encoder: any Encoder) throws {
        var body = encoder.container(keyedBy: Keys.self)
        try body.encodeIfPresent(cursor, forKey: .cursor)
        try body.encode(sync, forKey: .sync)
        try body.encode(state, forKey: .state)
        try body.encode(controls.actions, forKey: .actions)
        try body.encode(controls.blocked, forKey: .blocked)
    }
}

public struct Replica: Sendable {
    /// How many events up to the cursor, and how many ends of commits, are kept
    /// to compare with what arrives later.
    private static let recentLimit = 256
    /// How many events are held while an earlier one is missing.
    private static let heldLimit = 1024
    /// The most events that one commit may have.
    static let largestCommit = 256

    /// What the replica takes from the host.
    private enum Phase {
        /// Nothing, until an attach is answered.
        case closed(CloseReason)
        /// The same. The state cannot be continued.
        case stopped(ResyncReason)
        /// A snapshot of this incarnation, which is due.
        case snapshot(IncarnationID)
        /// Events that follow the cursor, or a newer snapshot.
        case events
    }

    public let session: SessionID
    private var phase = Phase.closed(.disconnected)
    /// The number of the latest attach.
    private var latest: UInt64 = 0
    /// While the latest attach has no answer: whether it named a position.
    private var asked: Bool?

    /// Always between two commits.
    public private(set) var state = SessionState()
    public private(set) var cursor: Cursor?
    /// Whether the host may continue from the cursor. Once this is false, only a
    /// start from nothing can help, whatever arrives and however often the
    /// connection drops.
    private var continues = false

    /// The highest sequence known to be committed.
    private var head: UInt64 = 0
    /// The highest sequence that should have arrived by now, because the host
    /// has sent it or a later one, or a result that comes after it.
    private var due: UInt64 = 0
    /// The events that the host sent in this history, by sequence, whether they
    /// were applied or not. A history goes on for as long as the host confirms
    /// the position that an attach names.
    private var events: [UInt64: Event] = [:]
    /// Where the host said in this history that a commit ends, in a result, in a
    /// snapshot or as the head. A snapshot also names the event there.
    private var ends: [UInt64: NamedEnd] = [:]
    /// Which events after the cursor came since the last attach was answered.
    /// They wait for an earlier one or for the end of their commit. Any others
    /// after the cursor only serve to compare.
    private var held: Set<UInt64> = []

    private struct NamedEnd {
        var event: EventID?
    }

    public private(set) var sync = SyncStatus.closed(.disconnected)
    /// Goes up with each attach whose answer does not confirm the position. What
    /// follows may then be another history, in which the ID of a request names
    /// something else. Whatever a view keeps about one belongs to the history it
    /// was made in.
    public private(set) var history = 0
    private var outbox = Outbox()

    public init(session: SessionID) {
        self.session = session
    }

    /// The frame that starts or recovers delivery. Send it once. From here on
    /// only the answer to this attach counts, not one to an earlier attach.
    public mutating func attach() -> Attach {
        // Only a snapshot can help after an event that this version does not
        // know and may not skip.
        var after: Position?
        if continues && !state.isFrozen, let cursor, let event = id(at: applied) {
            after = Position(cursor: cursor, event: event)
        }
        latest += 1
        asked = after != nil
        settle()
        return Attach(session: session, attach: latest, after: after)
    }

    /// The connection dropped without a `closed` frame.
    public mutating func disconnected() {
        if case .closed = phase { asked = nil } else { close(.disconnected) }
        settle()
    }

    /// The host sent a frame that cannot be read. It may have been an event or
    /// the answer to an attach, so the state cannot be continued.
    @discardableResult
    public mutating func unreadable() -> Delivery {
        var final: CloseReason?
        if case .closed(let reason) = phase {
            if asked == nil { return .ignored }
            if reason.isFinal { final = reason }
        }
        let delivery = stop(.invalid)
        if let final { close(final) }
        settle()
        return delivery
    }

    @discardableResult
    public mutating func receive(_ frame: HostFrame) -> Delivery {
        // Final. A device that is paired again starts with a new replica.
        if case .closed(.revoked) = phase { return .ignored }
        var delivery = Delivery.ignored
        do throws(ResyncReason) {
            switch frame {
            case .attached(let attached) where attached.session == session:
                delivery = try receive(attached)
            case .snapshot(let snapshot) where snapshot.session == session:
                delivery = try receive(snapshot)
            case .event(let event) where event.session == session:
                delivery = try receive(event)
            case .result(let result) where result.session == session:
                try receive(result)
            case .closed(let closed):
                delivery = receive(closed.reason)
            default:
                break
            }
        } catch {
            delivery = stop(error)
        }
        forgetOld()
        settle()
        return delivery
    }

    /// What `actor` can do here and now.
    public func controls(for actor: ActorID) -> Controls {
        let reason: Reason
        switch sync {
        case .live: return state.controls(for: actor)
        case .catchingUp: reason = .catchingUp
        case .gap: reason = .gap
        case .resync: reason = .resync
        case .closed: reason = .closed
        }
        return state.controls { _ in reason }
    }

    /// A new command that `actor` makes from what the replica shows, for the
    /// client to send. Nil unless the replica is live and the actor has access.
    ///
    /// An ID is for one command, so take a new random one each time. Nil also if
    /// this replica has used it before, or the actor has as far as the state
    /// shows.
    ///
    /// The replica keeps it until it knows what became of it. After every call
    /// that takes something from the host, see `resend` and `settled`.
    public mutating func command(for actor: ActorID, id: CommandID, body: CommandBody) -> Command? {
        guard sync == .live, let cursor,
            let known = state.actors.first(where: { $0.id == actor && !$0.revoked })
        else { return nil }
        let command = Command(
            session: session, incarnation: cursor.incarnation, fence: known.fence, id: id, body: body)
        return outbox.add(command, by: actor, in: state) ? command : nil
    }

    /// The commands whose outcome is still to come, the oldest first.
    public var unsettled: [Command] { outbox.unsettled }

    /// The commands to send again on this connection, once. There are some only
    /// after a lost connection, and only if the host still has the receipts that
    /// stop a second dispatch.
    public mutating func resend() -> [Command] {
        // An attach on this connection has to be answered. If the host did not
        // confirm the position, that has left every command in doubt.
        incarnation == nil ? [] : outbox.resend()
    }

    /// What became of commands since the last call. They are kept until someone
    /// asks.
    public mutating func settled() -> [Settled] {
        outbox.settled()
    }

    /// Takes back a command that never left the client, for example because it
    /// is too large to send.
    @discardableResult
    public mutating func forget(_ id: CommandID) -> Command? {
        outbox.forget(id)
    }

    public func checkpoint(for actor: ActorID) -> Checkpoint {
        Checkpoint(cursor: cursor, sync: sync, state: state, controls: controls(for: actor))
    }

    private var applied: UInt64 { cursor?.sequence ?? 0 }

    /// The first sequence after the cursor that is not here.
    private var missing: UInt64 {
        var next = applied + 1
        while held.contains(next) { next += 1 }
        return next
    }

    /// Everything up to `sequence` was committed and should be here by now.
    private mutating func expect(_ sequence: UInt64) throws(ResyncReason) {
        // The first event has sequence 1.
        if sequence == 0 { throw .invalid }
        head = max(head, sequence)
        due = max(due, sequence)
    }

    /// Work out the sync status after anything changed.
    private mutating func settle() {
        switch phase {
        case .closed(let reason): sync = .closed(reason)
        case .stopped(let reason): sync = asked == nil ? .resync(reason) : .catchingUp(head: head)
        case .snapshot: sync = .catchingUp(head: head)
        case .events:
            let missing = missing
            if missing <= due && asked == nil {
                sync = .gap(missing: missing)
            } else if applied < head {
                sync = .catchingUp(head: head)
            } else {
                sync = .live
            }
        }
        if case .events = phase {
            outbox.compare(state, applied: applied, isAll: sync == .live)
        }
    }

    /// The incarnation that events and snapshots must have now. Nil when neither
    /// counts.
    private var incarnation: IncarnationID? {
        switch phase {
        case .snapshot(let named): named
        case .events: cursor?.incarnation
        case .closed, .stopped: nil
        }
    }

    private func id(at sequence: UInt64) -> EventID? {
        events[sequence]?.id ?? ends[sequence]?.event
    }

    /// Whether everything the host said allows this event ID at this sequence.
    private func agrees(_ sequence: UInt64, _ id: EventID) -> Bool {
        events.allSatisfy { ($0.key == sequence) == ($0.value.id == id) }
            && ends.allSatisfy { end in end.value.event.map { (end.key == sequence) == ($0 == id) } ?? true }
    }

    /// The host says that a commit ends at `sequence`, and maybe with which event.
    private mutating func end(at sequence: UInt64, with id: EventID?) throws(ResyncReason) {
        if let id, !agrees(sequence, id) { throw .conflict }
        if let event = events[sequence], !event.endsCommit { throw .invalid }
        ends[sequence] = NamedEnd(event: ends[sequence]?.event ?? id)
    }

    /// Keep what still matters: what is held, and the last of what was said up to
    /// the cursor. Events after it that are not held have a limit too.
    private mutating func forgetOld() {
        let next = applied + 1
        held = held.filter { $0 >= next }
        func keepLast<Value>(_ said: inout [UInt64: Value]) {
            if said.count <= Self.recentLimit { return }
            let old = said.keys.filter { $0 < next }.sorted().dropLast(Self.recentLimit)
            for sequence in old { said[sequence] = nil }
        }
        keepLast(&events)
        keepLast(&ends)
        if held.isEmpty && events.count > Self.heldLimit {
            let far = events.keys.filter { $0 >= next }.sorted().dropFirst(Self.heldLimit)
            for sequence in far { events[sequence] = nil }
        }
    }

    private mutating func receive(_ reason: CloseReason) -> Delivery {
        // A final reason stays until an attach is answered or another one comes.
        if case .closed(let known) = phase, known.isFinal, !reason.isFinal {
            asked = nil
            return .ignored
        }
        close(reason)
        return .stopped
    }

    private mutating func close(_ reason: CloseReason) {
        outbox.disconnected()
        if reason.isFinal { outbox.giveUp() }
        phase = .closed(reason)
        asked = nil
    }

    private mutating func stop(_ reason: ResyncReason) -> Delivery {
        phase = .stopped(reason)
        asked = nil
        continues = false
        return .stopped
    }

    /// Go on from another state than the one that events led to.
    private mutating func replace(_ cursor: Cursor, _ state: SessionState) {
        self.state = state
        self.cursor = cursor
        continues = true
        phase = .events
    }

    private mutating func receive(_ attached: Attached) throws(ResyncReason) -> Delivery {
        guard attached.attach == latest, let named = asked else { return .ignored }
        asked = nil
        // `diverged` says that the host does not have the position.
        let confirmed = named && attached.next != .diverged
        continues = confirmed
        if !confirmed {
            history += 1
            // Nothing from another history counts against this one.
            events = [:]
            ends = [:]
        } else if let cursor {
            if cursor.incarnation != attached.incarnation { throw .incarnation }
            // It never goes back while the incarnation stays, so events were lost.
            if attached.head < head { throw .invalid }
        }
        head = attached.head
        // Whatever was held is sent again, an unfinished commit included. From
        // here on it only serves to compare.
        due = 0
        held = []
        if attached.next != .events {
            phase = .snapshot(attached.incarnation)
        } else if confirmed {
            phase = .events
        } else {
            replace(Cursor(incarnation: attached.incarnation, sequence: 0), SessionState())
        }
        try end(at: attached.head, with: nil)
        if !confirmed { outbox.doubt() }
        return .attached(confirmed: confirmed)
    }

    /// The answer to a command. One that was recorded says that a commit ends
    /// there. It comes after the events up to there, so any that are not here
    /// were lost. Nothing is recorded about a refused command.
    private mutating func receive(_ result: CommandResult) throws(ResyncReason) {
        if incarnation == nil { return }
        var refused = false
        if case .refused = result.outcome { refused = true }
        let known: UInt64
        if let sequence = result.sequence, !refused {
            try end(at: sequence, with: nil)
            try expect(sequence)
            known = sequence
        } else if result.sequence == nil && refused {
            // It names no event. So whatever the host had said before has to be here.
            known = head
        } else {
            throw .invalid
        }
        outbox.answered(result.command, at: known, result.outcome)
    }

    private mutating func receive(_ snapshot: Snapshot) throws(ResyncReason) -> Delivery {
        guard let incarnation else { return .ignored }
        if snapshot.attach != latest || asked != nil { return .ignored }
        if snapshot.cursor.incarnation != incarnation { throw .incarnation }
        let sequence = snapshot.cursor.sequence
        if snapshot.schema != 0 || sequence == 0 || sequence < head { throw .invalid }
        try end(at: sequence, with: snapshot.event)
        // The host has named nothing after `sequence`, so the snapshot covers
        // everything that was held.
        head = sequence
        replace(snapshot.cursor, snapshot.state)
        return .applied(0)
    }

    private mutating func receive(_ event: Event) throws(ResyncReason) -> Delivery {
        guard let incarnation else { return .ignored }
        if event.cursor.incarnation != incarnation { throw .incarnation }
        let sequence = event.cursor.sequence
        if !agrees(sequence, event.id) { throw .conflict }
        if let known = events[sequence], known != event { throw .conflict }
        if !event.endsCommit && ends[sequence] != nil { throw .invalid }
        try expect(sequence)

        let delivery: Delivery
        if case .snapshot = phase {
            // It comes again after the snapshot, which must not be older.
            delivery = .ignored
        } else if sequence <= applied || held.contains(sequence) {
            delivery = .duplicate
        } else if held.count >= Self.heldLimit && sequence != missing {
            return .ignored
        } else {
            held.insert(sequence)
            delivery = .held
        }
        if events[sequence] == nil { events[sequence] = event }
        return delivery == .held ? try applyCommits() : delivery
    }

    /// Apply every commit that is here from its first event to its last.
    private mutating func applyCommits() throws(ResyncReason) -> Delivery {
        let before = applied
        for next in (before + 1)..<missing {
            if events[next]?.endsCommit == true {
                for sequence in (applied + 1)...next {
                    if let event = events[sequence] {
                        state.apply(event)
                        cursor = event.cursor
                    }
                }
            } else if next - applied == UInt64(Self.largestCommit) {
                throw .invalid
            }
        }
        return applied == before ? .held : .applied(Int(applied - before))
    }

    /// For the test that what is kept for comparison has a limit.
    var kept: (events: Int, ends: Int, held: Int) {
        (events.count, ends.count, held.count)
    }
}
