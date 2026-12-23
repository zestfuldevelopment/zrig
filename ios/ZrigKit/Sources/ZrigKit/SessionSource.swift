/// What a person can ask of a session. The connection turns each into a command
/// with its own command ID.
public enum SessionIntent: Equatable, Sendable {
    case submit(text: String)
    case interrupt(TurnID)
    /// Carries the digest of the request as it was shown.
    case decide(RequestID, revision: UInt64, digest: WireString, answer: Answer)
}

/// Why the last thing asked for did not happen. It is not part of the session's
/// state, so the checkpoint does not carry it, and the next request replaces it.
public enum CommandProblem: Equatable, Sendable {
    case rejected(Reason)
    case refused(Reason)
    /// The log or the device's standing in it changed between what the person
    /// saw and the send. Nothing was sent.
    case outOfDate
    case tooLarge
}

public struct SessionUpdate: Equatable, Sendable {
    public var view: Checkpoint
    public var problem: CommandProblem?
    /// The host may or may not have acted on something asked earlier, and it is
    /// not sent again. This stays until the state shows that command, whatever is
    /// asked in the meantime.
    public var outcomeUnknown: Bool
    /// A message is queued and the host has not answered it.
    public var sending: Bool
    /// How many times the host has answered an attach, and how far behind it
    /// said this client was the last time.
    public var attaches: Int
    public var behind: UInt64

    public init(
        view: Checkpoint = Checkpoint(), problem: CommandProblem? = nil, outcomeUnknown: Bool = false,
        sending: Bool = false, attaches: Int = 0, behind: UInt64 = 0
    ) {
        self.view = view
        self.problem = problem
        self.outcomeUnknown = outcomeUnknown
        self.sending = sending
        self.attaches = attaches
        self.behind = behind
    }
}

/// The views' only way to a session.
public protocol SessionSource: Sendable {
    /// One consumer. Ending the iteration ends the connection.
    func updates() -> AsyncStream<SessionUpdate>
    /// `view` is what the person acted on. The command names what it shows. True
    /// if a command was queued. If not, what the person typed is still theirs.
    @discardableResult
    func send(_ intent: SessionIntent, on view: Checkpoint) async -> Bool
    /// Connect again after the host closed for a reason that only a person can
    /// decide to try past.
    func retry() async
    /// False while the app is in the background: iOS will not keep a socket, so
    /// it is closed, and opened again on return.
    func setActive(_ active: Bool) async
}

extension SessionSource {
    public func setActive(_ active: Bool) async {}
    public func retry() async {}
}
