// What a person is told about a command that did not simply succeed. The words
// are the terminal's, where they fit a phone (crates/zrig-terminal).

extension Settled {
    /// Empty for a command that was accepted, which needs no words.
    public var words: String {
        switch outcome {
        case .accepted: ""
        case nil: "Unknown outcome: \(what).\nCheck before you do it again."
        case .refused(let reason): "Refused, nothing happened: \(what).\nReason: \(reason.words)."
        case .rejected(.alreadyDecided) where isAnswer: "Your answer was not applied: another came first."
        // The box is empty by now, so it says which message this was.
        case .rejected(let reason): "Rejected: \(what).\nReason: \(reason.words)."
        }
    }

    private var isAnswer: Bool {
        if case .decide = command.body { true } else { false }
    }

    /// Which command this is about. No IDs: they mean nothing to a person. A
    /// quoted message stays on one line, so that no part of it can pass for a
    /// line of ours.
    private var what: String {
        switch command.body {
        case .submit(let submit): "your message ‹\(quoted(submit.text.text, limit: 60))›"
        case .decide: "your answer to a request"
        case .interrupt: "your interrupt"
        }
    }
}

/// One line of at most `limit` characters.
func quoted(_ text: String, limit: Int) -> String {
    let line = String(text.map { $0.isNewline ? "⏎" : $0 })
    return line.count > limit ? "\(line.prefix(limit))…" : line
}

extension Reason {
    /// In words for a person. One that this version does not know is quoted.
    var words: String {
        switch rawValue {
        case "not_admitted": "this device has no access"
        case "not_permitted": "this device may not do that"
        case "id_reused": "the command ID was already used"
        case "wrong_incarnation", "fenced": "the session history changed"
        case "wrong_session": "wrong session"
        case "malformed": "the host could not read it"
        case "overloaded": "the host has too much queued"
        case "unsupported_event": "an event this version cannot read"
        case "unknown_command": "the host does not know that command"
        case "expands_access": "it would or might widen the provider's access"
        case "not_ready": "the provider is not ready"
        case "busy": "a turn is active"
        case "unsupported": "not supported by this provider"
        case "unknown_turn": "no such turn"
        case "interrupted": "the turn was interrupted"
        case "turn_ended": "the turn has ended"
        case "already_requested": "already requested"
        case "unknown_request": "no such request"
        case "already_decided": "already answered"
        case "withdrawn": "the request was withdrawn"
        case "stale_revision": "the request changed"
        case "operation_changed": "the operation changed"
        case "not_answerable": "it cannot be answered here"
        case "invalid_answer": "the answer is not valid"
        case "catching_up": "catching up"
        case "gap": "events are missing"
        case "resync": "out of sync"
        case "closed": "not connected"
        default: "‹\(quoted(rawValue, limit: 32))›"
        }
    }
}
