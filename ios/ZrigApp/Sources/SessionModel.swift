import Observation
import ZrigKit

@MainActor @Observable
final class SessionModel {
    private(set) var update = SessionUpdate()
    var view: Checkpoint { update.view }
    let isSample: Bool
    private let source: (any SessionSource)?

    init(source: (any SessionSource)?) {
        self.source = source
        #if DEBUG
        isSample = source is SampleSession
        #else
        isSample = false
        #endif
    }

    func follow() async {
        guard let source else { return }
        for await next in source.updates() {
            update = next
        }
    }

    func setActive(_ active: Bool) {
        guard let source else { return }
        Task { await source.setActive(active) }
    }

    func send(_ intent: SessionIntent) {
        // What was on screen when the person acted.
        let seen = view
        Task { await source?.send(intent, on: seen) }
    }

    /// True if the message was queued, so the composer may let go of it.
    func submit(_ text: String) async -> Bool {
        let seen = view
        return await source?.send(.submit(text: text), on: seen) ?? false
    }

    func retry() {
        guard let source else { return }
        Task { await source.retry() }
    }
}
