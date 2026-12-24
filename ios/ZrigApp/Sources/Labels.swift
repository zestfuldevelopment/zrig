import ZrigKit

// The app's own words for protocol values. Host text is never put through these.

extension Checkpoint {
    var connectionLabel: String {
        switch sync {
        case .live: "Live"
        case .catchingUp: "Catching up"
        case .gap: "Recovering missed events"
        case .resync: "Out of step, reloading"
        case .closed(.disconnected): "Disconnected"
        case .closed(.revoked): "Access revoked"
        case .closed(.unauthorized): "Not authorised"
        case .closed(.unsupportedSchema): "Update needed"
        case .closed: "Closed by host"
        }
    }

    /// Whether the screen shows how things stand, and not only how they stood
    /// when this phone last heard.
    var isCurrent: Bool { sync == .live }

    /// Said once over the whole screen when nothing more is arriving.
    var lastKnownNote: String? {
        let received = state.run != nil || !state.items.isEmpty || !state.requests.isEmpty
        guard case .closed(let reason) = sync, received else { return nil }
        let note = "What you see here is the last this phone received."
        // Any other closing is followed by another attempt, without being asked.
        return reason.isFinal ? note : "\(note) It is updated when the connection returns."
    }

    func actorName(_ id: ActorID) -> String {
        Shown.inline(state.actors.first { $0.id == id }?.label.text ?? id.text)
    }

    /// What to know about the run before allowing anything.
    var sandboxWarning: String? {
        guard let run = state.run, run.status == .ready else { return nil }
        return switch run.sandbox {
        case .active: nil
        case .inactive: "No sandbox: what you allow runs with your own access"
        default: "It is not known whether the provider has a sandbox"
        }
    }

    /// Who else than a person here may approve. Nothing when every request comes
    /// to the user, and never the user when nobody knows.
    var approverNote: String? {
        guard let run = state.run, run.status == .ready else { return nil }
        return switch run.approver {
        case Approver.user?: nil
        case Approver.provider?: "The provider may approve some requests itself"
        default: "It is not known who approves requests"
        }
    }

    /// Closed for a reason that a person may try past.
    var canRetry: Bool {
        if case .closed(let reason) = sync { reason.isFinal && reason != .revoked } else { false }
    }

    /// Why the composer is off, when the host would say.
    var submitBlockedLabel: String? {
        guard let blocked = controls.blocked.first(where: { $0.action == .submit }) else { return nil }
        return switch blocked.reason {
        case .busy: "Busy with the current turn"
        case .notReady: "The provider is not ready"
        case .notPermitted: "This device may not send messages"
        case .notAdmitted: "This device has no access"
        case .unsupportedEvent: "Update the app: the host did something it cannot show"
        default: nil  // The connection banner already says it.
        }
    }

    var interruptLabel: String? {
        guard let turn = state.turns.last, let interrupt = turn.interrupts.last else { return nil }
        if turn.outcome == .completed { return "The turn completed before the interrupt" }
        return switch interrupt.dispatch?.status {
        case nil, .pending: "Interrupt requested"
        case .sent: "Interrupt sent, not confirmed"
        case .closed: "Interrupt closed by the provider, not confirmed"
        case .acknowledged:
            // Before the turn has ended a tool may yet start.
            turn.outcome != nil && !state.toolsMayRun(in: turn.id)
                ? "Interrupt acknowledged"
                : isCurrent
                    ? "Interrupt acknowledged. Tools may still be running."
                    : "Interrupt acknowledged. Tools might still have been running."
        case .refused: "Interrupt refused"
        case .unresolved: "Interrupt unresolved"
        }
    }
}

extension Item {
    /// How a tool ended, or nil if nothing has said that it did. What stopped it is
    /// named only if the provider said so.
    var endLabel: String? {
        guard let outcome else { return nil }
        return switch outcome {
        case .completed: "Done"
        // It may have run, in part or in full.
        case .failed: "Failed"
        case .cancelled:
            switch stoppedBy {
            case .person?: "Stopped by a person"
            case .timeLimit?: "Stopped at its time limit"
            default: "Stopped, cause unknown"
            }
        case .notRun: stoppedBy == nil ? "Not run" : "Not run, cancelled before it started"
        case .ended: "Ended, result unknown"
        case .unresolved: "Unresolved"
        default: "Unknown outcome ‹\(Shown.inline(outcome.rawValue))›"
        }
    }

    /// Said under a message, unless all of it is here or it is still being written.
    var cutLabel: String? {
        switch outcome {
        case nil, .completed?: nil
        case .unresolved?: "Cut off"
        default: endLabel
        }
    }
}

extension CommandProblem {
    var label: String {
        switch self {
        case .outOfDate: "The session changed as you did that. Nothing was sent."
        case .tooLarge: "That message is too large to send"
        }
    }
}

extension DispatchState {
    func deliveryLabel(current: Bool) -> String {
        switch status {
        case .pending: current ? "Waiting to reach the provider" : "Was waiting to reach the provider"
        case .sent: "Sent to the provider, not confirmed"
        case .closed: "The provider closed the request. It may not have used the answer."
        case .acknowledged: "Provider received it"
        case .refused: "Provider refused it"
        case .unresolved: "May not have reached the provider"
        }
    }
}

extension ApprovalOption {
    /// The provider's label may not say how long the answer holds.
    var consequence: String {
        let effect = effect == .allow ? "Allows" : "Denies"
        let scope =
            switch scope {
            case .once: "once"
            case .session: "for this session"
            case .persistent: "beyond this session"
            }
        return "\(effect) \(scope)" + (endsTurn ? ", ends the turn" : "")
    }
}
