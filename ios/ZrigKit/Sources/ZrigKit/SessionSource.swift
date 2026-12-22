/// What a person can ask of a session. The connection turns each into a command
/// with its own command ID.
public enum SessionIntent: Equatable, Sendable {
    case submit(text: String)
    case interrupt
    case decide(requestID: String, revision: UInt64, optionID: String)
}

/// The views' only way to a session.
public protocol SessionSource: Sendable {
    func states() -> AsyncStream<SessionViewState>
    func send(_ intent: SessionIntent) async
}
