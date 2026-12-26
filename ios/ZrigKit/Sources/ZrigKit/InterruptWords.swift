// What a person is told about an attempt to stop a turn (RIG-CMD-003, RIG-REN-001).
// The words are the terminal's, where they fit a phone (crates/zrig-terminal).

/// What became of the last attempt to stop the latest turn.
public struct InterruptWords: Equatable, Sendable {
    /// Says so if the turn has not ended: an answer of the provider does not say that
    /// it has stopped anything.
    public let status: String
    /// Why it was refused, in words from outside.
    public let refusal: WireString?
    /// What a person can do once the attempt has failed or takes long.
    public let wayOut: String?
}

/// What the button that stops a turn says.
public struct StopButton: Equatable, Sendable {
    public let label: String
    /// To read before pressing it, if it is only an attempt.
    public let note: String?
}

extension Checkpoint {
    /// Unless somebody has seen this version of the provider stop, a person can only try,
    /// and should not rely on it (RIG-PRV-004). The label stays while the run goes on.
    public var stopButton: StopButton {
        let run = state.run.flatMap { $0.status == .ready ? $0 : nil }
        guard let run, run.capabilities["interrupt"] != .supported, run.capabilities["interrupt"] != .unsupported
        else { return StopButton(label: "Stop", note: nil) }
        let offered = controls.actions.contains { if case .interrupt = $0 { true } else { false } }
        return StopButton(
            label: "Try to stop",
            note: offered ? "zrig has not checked whether this provider version stops" : nil)
    }

    public var interruptWords: InterruptWords? {
        guard let turn = state.turns.last, let interrupt = turn.interrupts.last else { return nil }
        let current = sync == .live
        let answer = interrupt.dispatch?.status
        let refusal = answer == .refused ? interrupt.dispatch?.detail : nil
        let attempt =
            switch answer {
            case nil, .pending: "Interrupt requested"
            case .sent: "Interrupt sent, not confirmed"
            case .closed: "Interrupt closed by the provider, not confirmed"
            case .acknowledged: "Interrupt acknowledged"
            case .refused: "Interrupt refused"
            case .unresolved: "Interrupt unresolved"
            }

        if let outcome = turn.outcome {
            // In which order the two came is not known here.
            if outcome == .completed {
                return InterruptWords(status: "The turn completed anyway", refusal: nil, wayOut: nil)
            }
            let tools = current ? "Tools may still be running." : "Tools might still have been running."
            let status = state.toolsMayRun(in: turn.id) ? "\(attempt). \(tools)" : attempt
            return InterruptWords(status: status, refusal: refusal, wayOut: nil)
        }

        // A refusal can come because the turn has just ended, and the end of it later.
        var status = "\(attempt). The turn \(current ? "has" : "had") not ended."
        let goesOn = interrupt.delayed == true && answer != .refused
        if goesOn {
            let said =
                switch answer {
                case .acknowledged:
                    "The provider acknowledged the interrupt, but \(current ? "has" : "had") not ended the turn."
                case .unresolved: "It is not known whether the provider got the interrupt."
                default: "The provider \(current ? "has" : "had") not acknowledged the interrupt."
                }
            status = "The turn \(current ? "is" : "was") still running. \(said)"
        }
        var wayOut: String?
        // While an attempt may still work, there is nothing to do yet.
        if current && (goesOn || answer == .refused || answer == .unresolved) {
            wayOut =
                (allows(.interrupt(turn.id)) ? "You can try again. " : "")
                + "If zrig started this host, you can end it on the computer with zrig stop. "
                + "Commands that are running may go on."
        }
        return InterruptWords(status: status, refusal: refusal, wayOut: wayOut)
    }
}
