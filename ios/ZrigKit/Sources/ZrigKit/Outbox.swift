/// Commands sent but not yet answered. A retry keeps its command ID, so the host
/// can return the first result instead of acting twice (RIG-CMD-001).
public struct Outbox<Command: Equatable & Sendable>: Sendable {
    public struct Entry: Equatable, Sendable {
        public let id: String
        public let command: Command
        /// The log incarnation the command was first sent under.
        public let incarnation: String
    }

    public private(set) var pending: [Entry] = []

    public init() {}

    /// False if the ID is already pending; the earlier command is kept.
    @discardableResult
    public mutating func add(id: String, command: Command, incarnation: String) -> Bool {
        guard !pending.contains(where: { $0.id == id }) else { return false }
        pending.append(Entry(id: id, command: command, incarnation: incarnation))
        return true
    }

    @discardableResult
    public mutating func resolve(id: String) -> Command? {
        guard let index = pending.firstIndex(where: { $0.id == id }) else { return nil }
        return pending.remove(at: index).command
    }

    /// After a reconnect: what to send again, and what must be reported as
    /// outcome unknown. A new incarnation may have lost the host's record of
    /// earlier command IDs, so those are never sent again.
    public mutating func reconnected(incarnation: String) -> (resend: [Entry], unknown: [Entry]) {
        let unknown = pending.filter { $0.incarnation != incarnation }
        pending.removeAll { $0.incarnation != incarnation }
        return (pending, unknown)
    }
}
