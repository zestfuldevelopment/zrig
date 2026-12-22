/// Commands sent but not yet answered. A retry sends the same command with the
/// same ID, so the host returns the first result instead of acting twice
/// (RIG-CMD-001).
public struct Outbox: Sendable {
    public private(set) var pending: [Command] = []

    public init() {}

    /// False if the ID is already pending; the earlier command is kept.
    @discardableResult
    public mutating func add(_ command: Command) -> Bool {
        guard !pending.contains(where: { $0.id == command.id }) else { return false }
        pending.append(command)
        return true
    }

    @discardableResult
    public mutating func resolve(_ result: CommandResult) -> Command? {
        guard
            let index = pending.firstIndex(where: {
                $0.id == result.command && $0.session == result.session
            })
        else { return nil }
        return pending.remove(at: index)
    }

    /// After an attach was answered: what to send again. Unless the host has the
    /// position that the attach named, the record that stops a second dispatch
    /// may be lost, so nothing is sent again and every outcome is unknown.
    public mutating func attached(
        _ attached: Attached, confirmed: Bool
    ) -> (resend: [Command], unknown: [Command]) {
        let unknown = abandon(attached.session) { !confirmed || $0.incarnation != attached.incarnation }
        return (pending.filter { $0.session == attached.session }, unknown)
    }

    /// Takes out what must never be sent again, and returns it.
    public mutating func abandon(
        _ session: SessionID, where lost: (Command) -> Bool = { _ in true }
    ) -> [Command] {
        let taken = pending.filter { $0.session == session && lost($0) }
        pending.removeAll { $0.session == session && lost($0) }
        return taken
    }
}
