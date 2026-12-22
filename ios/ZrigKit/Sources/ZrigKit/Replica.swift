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

public enum ResyncReason: String, Sendable, Encodable {
    /// One sequence with two events, or one event ID at two sequences.
    case conflict
    /// Something from another incarnation than the one attached to.
    case incarnation
    /// The host broke the contract in another way. Examples are a snapshot that
    /// goes back, a commit without an end and a frame that cannot be read.
    case invalid
}

/// What happened to one frame.
public enum Delivery: Equatable, Sendable {
    case applied(Int)
    case duplicate
    case held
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
    /// How many applied events are kept to compare with later duplicates.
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
    /// The event at the cursor.
    private var last: EventID?
    /// Whether the host may continue from the cursor. Once this is false, only a
    /// start from nothing can help, whatever arrives and however often the
    /// connection drops.
    private var continues = false

    /// The highest sequence known to be committed.
    private var head: UInt64 = 0
    /// The highest sequence that should have arrived by now, because the host
    /// has sent it or a later one, or a result that comes after it.
    private var due: UInt64 = 0
    /// The last applied events, by sequence.
    private var recent: [UInt64: Event] = [:]
    /// Events after the cursor, by sequence. They wait for an earlier event or
    /// for the end of their commit.
    private var held: [UInt64: Event] = [:]

    public private(set) var sync = SyncStatus.closed(.disconnected)

    public init(session: SessionID) {
        self.session = session
    }

    /// The frame that starts or recovers delivery. Send it once. From here on
    /// only the answer to this attach counts, not one to an earlier attach.
    public mutating func attach() -> Attach {
        // Only a snapshot can help after an event that this version does not
        // know and may not skip.
        var after: Position?
        if continues && !state.isFrozen, let cursor, let last {
            after = Position(cursor: cursor, event: last)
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

    /// The host sent a frame that cannot be read. It may have been an event, so
    /// the state cannot be continued.
    @discardableResult
    public mutating func unreadable() -> Delivery {
        if case .closed = phase { return .ignored }
        let delivery = stop(.invalid)
        settle()
        return delivery
    }

    @discardableResult
    public mutating func receive(_ frame: HostFrame) -> Delivery {
        // Final. A device that is paired again starts with a new replica.
        if case .closed(.revoked) = phase { return .ignored }
        let delivery: Delivery
        switch frame {
        case .attached(let attached) where attached.session == session:
            delivery = receive(attached)
        case .snapshot(let snapshot) where snapshot.session == session:
            delivery = receive(snapshot)
        case .event(let event) where event.session == session:
            delivery = receive(event)
        case .result(let result) where result.session == session:
            // It comes after the events up to its sequence, so any that are not
            // here were lost.
            if case .events = phase, let sequence = result.sequence { expect(sequence) }
            delivery = .ignored
        case .closed(let closed):
            close(closed.reason)
            delivery = .stopped
        default:
            delivery = .ignored
        }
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

    public func checkpoint(for actor: ActorID) -> Checkpoint {
        Checkpoint(cursor: cursor, sync: sync, state: state, controls: controls(for: actor))
    }

    private var applied: UInt64 { cursor?.sequence ?? 0 }

    /// The first sequence after the cursor that is not here.
    private var missing: UInt64 {
        var next = applied + 1
        while held[next] != nil { next += 1 }
        return next
    }

    private mutating func expect(_ sequence: UInt64) {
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
    }

    private mutating func close(_ reason: CloseReason) {
        phase = .closed(reason)
        asked = nil
    }

    private mutating func stop(_ reason: ResyncReason) -> Delivery {
        phase = .stopped(reason)
        asked = nil
        continues = false
        return .stopped
    }

    private mutating func replace(_ cursor: Cursor, _ last: EventID?, _ state: SessionState) {
        self.state = state
        self.cursor = cursor
        self.last = last
        continues = true
        recent = [:]
        held = [:]
        phase = .events
    }

    private mutating func receive(_ attached: Attached) -> Delivery {
        guard attached.attach == latest, let named = asked else { return .ignored }
        asked = nil
        // `diverged` says that the host does not have the position.
        continues = named && attached.next != .diverged
        if continues, let cursor {
            if cursor.incarnation != attached.incarnation { return stop(.incarnation) }
            if attached.head < cursor.sequence { return stop(.invalid) }
        }
        head = attached.head
        // Whatever came before is sent again, an unfinished commit included.
        due = 0
        held = [:]
        if attached.next != .events {
            phase = .snapshot(attached.incarnation)
        } else if continues {
            phase = .events
        } else {
            replace(Cursor(incarnation: attached.incarnation, sequence: 0), nil, SessionState())
        }
        return .ignored
    }

    private mutating func receive(_ snapshot: Snapshot) -> Delivery {
        let incarnation: IncarnationID
        switch phase {
        case .snapshot(let named): incarnation = named
        case .events where cursor != nil: incarnation = cursor!.incarnation
        default: return .ignored
        }
        if snapshot.attach != latest || asked != nil { return .ignored }
        if snapshot.cursor.incarnation != incarnation { return stop(.incarnation) }
        let sequence = snapshot.cursor.sequence
        if snapshot.schema != 0 || sequence == 0 || sequence < head { return stop(.invalid) }
        let known = sequence == applied ? last : held[sequence]?.id
        if continues, let known, known != snapshot.event { return stop(.conflict) }
        head = sequence
        replace(snapshot.cursor, snapshot.event, snapshot.state)
        return .applied(0)
    }

    private mutating func receive(_ event: Event) -> Delivery {
        guard case .events = phase, let cursor else { return .ignored }
        if event.cursor.incarnation != cursor.incarnation { return stop(.incarnation) }
        let (applied, sequence) = (cursor.sequence, event.cursor.sequence)
        // After a snapshot, the ID of its last event is all there is to compare.
        if (sequence == applied) != (last == event.id) { return stop(.conflict) }
        for known in [recent.values, held.values].joined() {
            let samePlace = known.cursor.sequence == sequence
            if samePlace && known == event { return .duplicate }
            if samePlace || known.id == event.id { return stop(.conflict) }
        }
        if sequence <= applied { return .duplicate }  // Too old to compare.
        expect(sequence)
        if held.count >= Self.heldLimit && sequence != missing { return .ignored }
        held[sequence] = event
        return applyCommits()
    }

    /// Apply every commit that is here from its first event to its last.
    private mutating func applyCommits() -> Delivery {
        var count = 0
        var next = applied + 1
        var open = 0
        while let event = held[next] {
            open += 1
            if event.endsCommit {
                for sequence in (applied + 1)...next {
                    if let event = held.removeValue(forKey: sequence) {
                        state.apply(event)
                        cursor = event.cursor
                        last = event.id
                        recent[sequence] = event
                        if sequence > UInt64(Self.recentLimit) {
                            recent[sequence - UInt64(Self.recentLimit)] = nil
                        }
                    }
                }
                count += open
                open = 0
            } else if open == Self.largestCommit {
                return stop(.invalid)
            }
            next += 1
        }
        return count == 0 ? .held : .applied(count)
    }
}
