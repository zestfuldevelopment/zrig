/// What a person can ask of a session. The connection turns each into a command
/// with its own command ID.
public enum SessionIntent: Equatable, Sendable {
    case submit(text: String)
    case interrupt(TurnID)
    /// Carries the digest of the request as it was shown.
    case decide(RequestID, revision: UInt64, digest: WireString, answer: Answer)
}

/// Why the last thing asked for did not happen, or may not have. It is not part
/// of the session's state, so the checkpoint does not carry it.
public enum CommandProblem: Equatable, Sendable {
    case rejected(Reason)
    case refused(Reason)
    /// The host may or may not have acted. It is not sent again.
    case outcomeUnknown
    case tooLarge
}

public struct SessionUpdate: Equatable, Sendable {
    public var view: Checkpoint
    public var problem: CommandProblem?

    public init(view: Checkpoint = Checkpoint(), problem: CommandProblem? = nil) {
        self.view = view
        self.problem = problem
    }
}

/// The views' only way to a session.
public protocol SessionSource: Sendable {
    /// One consumer. Ending the iteration ends the connection.
    func updates() -> AsyncStream<SessionUpdate>
    func send(_ intent: SessionIntent) async
}
