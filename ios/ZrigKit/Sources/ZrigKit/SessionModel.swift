import Observation

/// What the screen shows and does. It is here, and not in the app, so that the
/// package tests can reach it.
@MainActor @Observable
public final class SessionModel {
    public private(set) var update = SessionUpdate()
    public var view: Checkpoint { update.view }
    /// The message being typed.
    public var draft = "" {
        didSet {
            #if DEBUG
                record("draft[\(draft)]")
            #endif
        }
    }
    #if DEBUG
        /// What a sample's draft, Send, focus, screen and app state did, in order,
        /// each with the milliseconds since the model was made. A failed UI test
        /// prints it.
        public private(set) var sampleHistory: [String] = []
        private let made = ContinuousClock.now
        /// The updates of the screen since the last entry, and when the latest came.
        /// Counted without a word, so that an update draws nothing more than it did:
        /// they are written with the next entry.
        @ObservationIgnored private var updates = 0
        @ObservationIgnored private var updated = 0 as Int64

        public func record(_ event: String) {
            guard isSample else { return }
            // Beside a loss of focus, to show whether the screen was drawn again
            // (ZRIG-91). A run of updates is one entry, so that it pushes little out.
            let before = updates == 0 ? [] : ["\(updated) update \(updates)"]
            updates = 0
            sampleHistory = Array((sampleHistory + before + ["\(age) \(event)"]).suffix(200))
        }

        /// Milliseconds since the model was made.
        private var age: Int64 {
            let age = (ContinuousClock.now - made).components
            return age.seconds * 1000 + age.attoseconds / 1_000_000_000_000_000
        }
    #endif
    /// Nothing but white space, which is not sent. The terminal has the same rule.
    public var draftIsBlank: Bool { draft.unicodeScalars.allSatisfy(\.properties.isWhitespace) }
    public let isSample: Bool
    private let source: (any SessionSource)?
    private var dismissed: Set<CommandID> = []
    /// What the person has still to hear about what became of commands: unknown
    /// outcomes first, and the newest of each kind first. Each stays until the
    /// person dismisses it.
    public var notices: [Settled] {
        let open = update.notices.reversed().filter { !dismissed.contains($0.command.id) }
        return open.filter { $0.outcome == nil } + open.filter { $0.outcome != nil }
    }

    public func dismiss(_ notice: Settled) {
        dismissed.insert(notice.command.id)
    }

    public init(source: (any SessionSource)?, isSample: Bool = false) {
        self.source = source
        self.isSample = isSample
    }

    public func follow() async {
        guard let source else { return }
        for await next in source.updates() {
            apply(next)
        }
    }

    func apply(_ next: SessionUpdate) {
        update = next
        #if DEBUG
            if isSample {
                updates += 1
                updated = age
            }
        #endif
    }

    public func setActive(_ active: Bool) {
        guard let source else { return }
        Task { await source.setActive(active) }
    }

    public func send(_ intent: SessionIntent) {
        // What was on screen when the person acted.
        let seen = view
        Task { await source?.send(intent, on: seen) }
    }

    /// Sends the draft, and lets go of it only if it was queued.
    @discardableResult
    public func submitDraft() -> Task<Void, Never> {
        // Both are read at the tap. By the time the task runs, the screen may
        // show something else.
        let text = draft
        let seen = view
        #if DEBUG
            record("send[\(text)]")
        #endif
        if draftIsBlank { return Task {} }
        return Task {
            let queued = await source?.send(.submit(text: text), on: seen) ?? false
            #if DEBUG
                record("queued \(queued)")
            #endif
            // Keep what was typed since.
            if queued, draft == text { draft = "" }
        }
    }

    public func retry() {
        guard let source else { return }
        Task { await source.retry() }
    }
}
