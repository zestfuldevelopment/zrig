/// A position in one host log. A lost or restored log gets a new incarnation,
/// so a reused sequence number is never mistaken for one already applied.
public struct LogCursor: Hashable, Codable, Sendable {
    public var incarnation: String
    public var sequence: UInt64

    public init(incarnation: String, sequence: UInt64) {
        self.incarnation = incarnation
        self.sequence = sequence
    }
}

/// What the replay rules need to know about an event. `Equatable` must cover the
/// whole event, so that one ID or sequence with two contents is detected.
public protocol ReplayEvent: Equatable, Sendable {
    var eventID: String { get }
    var cursor: LogCursor { get }
}

public enum IntegrityError: Error, Equatable, Sendable {
    /// Two different events claim one sequence.
    case sequenceConflict(sequence: UInt64)
    /// One event ID appears at two sequences.
    case eventIDReused(id: String)
}

public enum ReplayOutcome<Event: ReplayEvent>: Equatable, Sendable {
    /// Apply these to the projection, in order.
    case apply([Event])
    case duplicate
    /// Held back. Ask the host for everything after `after`.
    case gap(after: UInt64)
    /// Discard the projection and start again from a snapshot.
    case resyncRequired(ResyncReason)
    /// The host log contradicts itself. Nothing more is applied until `reset`.
    case corrupt(IntegrityError)
}

public enum ResyncReason: Equatable, Sendable {
    case newIncarnation(String)
    case tooFarBehind
}

/// Orders and deduplicates incoming events (RIG-EVT-002). Sequences start at 1;
/// a cursor at sequence 0 has applied nothing.
public struct ReplayLog<Event: ReplayEvent>: Sendable {
    public private(set) var cursor: LogCursor
    private var applied: [UInt64: Event] = [:]
    private var held: [UInt64: Event] = [:]
    private var sequenceByID: [String: UInt64] = [:]
    private var failure: IntegrityError?
    private let capacity: Int

    /// `capacity` bounds both the held events and the applied events that are
    /// still remembered for comparison.
    public init(cursor: LogCursor, capacity: Int = 4096) {
        precondition(capacity > 0)
        self.cursor = cursor
        self.capacity = capacity
    }

    public mutating func reset(to cursor: LogCursor) {
        self = ReplayLog(cursor: cursor, capacity: capacity)
    }

    public mutating func receive(_ event: Event) -> ReplayOutcome<Event> {
        if let failure { return .corrupt(failure) }
        guard event.cursor.incarnation == cursor.incarnation else {
            return .resyncRequired(.newIncarnation(event.cursor.incarnation))
        }
        let sequence = event.cursor.sequence

        if let known = sequenceByID[event.eventID], known != sequence {
            return fail(.eventIDReused(id: event.eventID))
        }
        if let existing = applied[sequence] ?? held[sequence] {
            return existing == event ? .duplicate : fail(.sequenceConflict(sequence: sequence))
        }
        // Older than what is remembered (or than the snapshot): cannot compare.
        if sequence <= cursor.sequence { return .duplicate }

        if sequence != cursor.sequence + 1 {
            guard held.count < capacity else { return .resyncRequired(.tooFarBehind) }
            held[sequence] = event
            sequenceByID[event.eventID] = sequence
            return .gap(after: cursor.sequence)
        }

        sequenceByID[event.eventID] = sequence
        var ready = [event]
        commit(event)
        while let next = held.removeValue(forKey: cursor.sequence + 1) {
            ready.append(next)
            commit(next)
        }
        return .apply(ready)
    }

    private mutating func commit(_ event: Event) {
        cursor.sequence = event.cursor.sequence
        applied[cursor.sequence] = event
        if cursor.sequence > UInt64(capacity),
            let old = applied.removeValue(forKey: cursor.sequence - UInt64(capacity))
        {
            sequenceByID[old.eventID] = nil
        }
    }

    private mutating func fail(_ error: IntegrityError) -> ReplayOutcome<Event> {
        failure = error
        return .corrupt(error)
    }
}
