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

    func actorName(_ id: ActorID) -> String {
        state.actors.first { $0.id == id }?.label.text ?? id.text
    }

    /// What to know about the run before allowing anything.
    var sandboxWarning: String? {
        guard let run = state.run, run.status == .ready else { return nil }
        return switch run.sandbox {
        case .active: nil
        case .inactive: "No sandbox: what you allow runs with your own access"
        default: "The provider has not said whether it has a sandbox"
        }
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
        case .acknowledged: "Interrupt acknowledged. Tools may still be running."
        case .refused: "Interrupt refused"
        case .unresolved: "Interrupt unresolved"
        }
    }
}

extension CommandProblem {
    var label: String {
        switch self {
        case .rejected(.alreadyDecided): "Someone else had already answered"
        case .rejected(let reason): "The host turned that down (\(reason.rawValue))"
        case .refused(let reason): "The host did not act on that (\(reason.rawValue))"
        case .outcomeUnknown: "Outcome unknown: the host may or may not have done what you last asked"
        case .tooLarge: "That message is too large to send"
        }
    }
}

extension DispatchState {
    var deliveryLabel: String {
        switch status {
        case .pending: "Waiting to reach the provider"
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
