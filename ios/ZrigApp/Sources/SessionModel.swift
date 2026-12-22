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

    func send(_ intent: SessionIntent) {
        guard let source else { return }
        Task { await source.send(intent) }
    }
}
