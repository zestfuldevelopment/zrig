#if DEBUG
import ZrigKit

/// Fixed data for working on layout before a host exists. It is not a fake
/// provider and nothing it does is evidence for a requirement.
actor SampleSession: SessionSource {
    private var state = SessionViewState(
        connection: .live,
        items: [
            .message(id: "m1", role: .user, text: "Run the tests."),
            .tool(ToolCall(id: "t1", name: "shell", status: .running, input: "cargo test")),
            .message(id: "m2", role: .assistant, text: "**Allow this command?** [y/N]"),
            .unsupported(id: "u1", type: "sample.unknown"),
        ],
        requests: [
            PendingRequest(
                id: "r1", revision: 1, kind: .approval, prompt: "Run this command?", scope: "cargo test",
                options: [.init(id: "allow", label: "Allow once"), .init(id: "deny", label: "Deny")])
        ],
        actions: [.submit, .interrupt, .decide(requestID: "r1", revision: 1)]
    )
    private var continuation: AsyncStream<SessionViewState>.Continuation?
    private var submitted = 0

    init(connection: ConnectionStatus = .live) {
        state.connection = connection
    }

    nonisolated func states() -> AsyncStream<SessionViewState> {
        AsyncStream { continuation in
            Task { await self.attach(continuation) }
        }
    }

    private func attach(_ continuation: AsyncStream<SessionViewState>.Continuation) {
        self.continuation = continuation
        continuation.yield(state)
    }

    func send(_ intent: SessionIntent) {
        switch intent {
        case .submit(let text):
            submitted += 1
            state.items.append(.message(id: "s\(submitted)", role: .user, text: text))
        case .interrupt:
            state.interrupt = .requested
            state.actions.remove(.interrupt)
        case .decide(let requestID, let revision, _):
            guard state.actions.remove(.decide(requestID: requestID, revision: revision)) != nil else { return }
            state.requests.removeAll { $0.id == requestID }
        }
        continuation?.yield(state)
    }
}
#endif
