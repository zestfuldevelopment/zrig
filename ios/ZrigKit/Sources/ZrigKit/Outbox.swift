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

    /// After attaching again: what to send, and what to report as outcome
    /// unknown. A diverged or new incarnation may have lost the record that stops
    /// a second dispatch, so those are never sent again.
    public mutating func attached(_ attached: Attached) -> (resend: [Command], unknown: [Command]) {
        func lost(_ command: Command) -> Bool {
            command.session == attached.session
                && (attached.next == .diverged || command.incarnation != attached.incarnation)
        }
        let unknown = pending.filter(lost)
        pending.removeAll(where: lost)
        return (pending.filter { $0.session == attached.session }, unknown)
    }
}
