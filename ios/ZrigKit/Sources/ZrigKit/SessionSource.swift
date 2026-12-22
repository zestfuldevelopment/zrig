/// What a person can ask of a session. The connection turns each into a command
/// with its own command ID.
public enum SessionIntent: Equatable, Sendable {
    case submit(text: String)
    case interrupt(TurnID)
    /// Carries the digest of the request as it was shown.
    case decide(RequestID, revision: UInt64, digest: WireString, answer: Answer)
}

/// The views' only way to a session.
public protocol SessionSource: Sendable {
    func checkpoints() -> AsyncStream<Checkpoint>
    func send(_ intent: SessionIntent) async
}
