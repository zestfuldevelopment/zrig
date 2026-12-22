// A client's copy of one session: a port of crates/zrig-core/src/replica.rs.

/// How the replica stands relative to the host. Actions are offered only when
/// it is live.
public enum SyncStatus: Equatable, Sendable, Encodable {
    case live
    case catchingUp(head: UInt64)
    /// A later event arrived first. Attach again to recover from `missing`.
    case gap(missing: UInt64)
    /// The replica cannot go on. Attach again from nothing.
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
    case incarnation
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

    public let session: SessionID
    public private(set) var state = SessionState()
    public private(set) var cursor: Cursor?
    public private(set) var sync = SyncStatus.closed(.disconnected)
    private var last: EventID?
    private var head: UInt64 = 0
    private var awaitingSnapshot = false
    private var recent: [Event] = []
    private var held: [UInt64: Event] = [:]
    /// The history the last attach reply named. A snapshot must be of it.
    private var incarnation: IncarnationID?
    /// Set by a conflict or a change of history. Until the replica has been
    /// rebuilt from nothing and caught up, it offers no old position and nothing
    /// is actionable.
    private var recovering = false

    public init(session: SessionID) {
        self.session = session
    }

    /// The frame that starts or recovers delivery.
    public var attach: Attach {
        if recovering { return Attach(session: session) }
        guard let cursor, let last else { return Attach(session: session) }
        return Attach(session: session, after: Position(cursor: cursor, event: last))
    }

    /// The connection dropped without a `closed` frame.
    public mutating func disconnected() {
        if !isClosed { close(.disconnected) }
    }

    @discardableResult
    public mutating func receive(_ frame: HostFrame) -> Delivery {
        switch frame {
        case .attached(let attached) where attached.session == session:
            return receive(attached)
        case .snapshot(let snapshot) where snapshot.session == session:
            return receive(snapshot)
        case .event(let event) where event.session == session:
            return receive(event)
        case .result(let result) where result.session == session:
            // A later sequence than applied means the last events were lost.
            // A replica in resync stays there: the Rust draft does not check this.
            if let sequence = result.sequence, !isClosed, !isResync {
                head = max(head, sequence)
                settle()
            }
            return .ignored
        case .closed(let closed):
            close(closed.reason)
            return .stopped
        default:
            return .ignored
        }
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
    private var isClosed: Bool { if case .closed = sync { true } else { false } }
    private var isResync: Bool { if case .resync = sync { true } else { false } }

    private mutating func close(_ reason: CloseReason) {
        held = [:]
        sync = .closed(reason)
    }

    private mutating func stop(_ reason: ResyncReason) -> Delivery {
        recovering = true
        held = [:]
        sync = .resync(reason)
        return .stopped
    }

    private mutating func settle() {
        // While a snapshot is due, the cursor may belong to a longer history that
        // was lost. The Rust draft raises `head` to it and then never goes live.
        if awaitingSnapshot {
            sync = .catchingUp(head: head)
            return
        }
        // Caught up on a rebuilt history.
        if recovering && held.isEmpty && applied >= head { recovering = false }
        head = max(head, applied)
        if !held.isEmpty {
            sync = .gap(missing: applied &+ 1)
        } else if applied < head {
            sync = .catchingUp(head: head)
        } else {
            sync = .live
        }
    }

    private mutating func receive(_ attached: Attached) -> Delivery {
        let continues = attach.after != nil
        // A position the host says it knows cannot be in another history, or
        // ahead of its head. `diverged` says it does not know ours.
        if continues && attached.next != .diverged {
            if cursor?.incarnation != attached.incarnation { return stop(.incarnation) }
            if attached.head < applied { return stop(.conflict) }
        }
        held = [:]
        head = attached.head
        incarnation = attached.incarnation
        awaitingSnapshot = attached.next != .events
        if !awaitingSnapshot && !continues {
            reset(to: Cursor(incarnation: attached.incarnation, sequence: 0))
        }
        settle()
        return .ignored
    }

    private mutating func reset(to cursor: Cursor) {
        state = SessionState()
        self.cursor = cursor
        last = nil
        recent = []
    }

    private mutating func receive(_ snapshot: Snapshot) -> Delivery {
        if isClosed { return .ignored }
        // After a conflict, only a snapshot that answers a new attach counts.
        if isResync { return .ignored }
        guard snapshot.schema == 0 else { return stop(.conflict) }
        guard snapshot.cursor.incarnation == incarnation else { return stop(.incarnation) }
        // Not older than the head just announced, or than what is applied.
        guard snapshot.cursor.sequence >= (awaitingSnapshot ? head : applied) else { return stop(.conflict) }
        reset(to: snapshot.cursor)
        state = snapshot.state
        last = snapshot.event
        awaitingSnapshot = false
        held = [:]
        head = max(head, snapshot.cursor.sequence)
        settle()
        return .applied(0)
    }

    private mutating func receive(_ event: Event) -> Delivery {
        if awaitingSnapshot || isClosed || isResync { return .ignored }
        guard cursor?.incarnation == event.cursor.incarnation else { return stop(.incarnation) }

        let sequence = event.cursor.sequence
        for known in [recent, Array(held.values)].joined() {
            let samePlace = known.cursor.sequence == sequence
            if samePlace && known == event { return .duplicate }
            if samePlace || known.id == event.id { return stop(.conflict) }
        }
        if sequence <= applied { return .duplicate }  // Too old to compare.
        head = max(head, sequence)
        if sequence > applied &+ 1 {
            if held.count < Self.heldLimit { held[sequence] = event }
            sync = .gap(missing: applied &+ 1)
            return .held
        }

        var count = 0
        var next: Event? = event
        while let event = next {
            state.apply(event)
            last = event.id
            cursor = event.cursor
            next = held.removeValue(forKey: event.cursor.sequence &+ 1)
            if recent.count == Self.recentLimit { recent.removeFirst() }
            recent.append(event)
            count += 1
        }
        settle()
        return .applied(count)
    }
}
