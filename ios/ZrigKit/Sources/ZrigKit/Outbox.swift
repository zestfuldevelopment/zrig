// The commands of a client, until it is known what became of them: a port of
// crates/zrig-core/src/outbox.rs, which keeps the rules of "Unanswered
// commands" in the contract (RIG-CMD-001).

/// What became of a command. Each one is reported once.
public struct Settled: Equatable, Sendable {
    public var command: Command
    /// Nil means that nobody knows. The command may have had its effect. Show
    /// that, and let the person look before they do it again.
    public var outcome: Outcome?

    public init(command: Command, outcome: Outcome?) {
        self.command = command
        self.outcome = outcome
    }
}

struct Outbox: Sendable {
    /// Which copies of a command the host may have got.
    private enum Copies {
        /// One, on this connection.
        case one
        /// The connection is lost that had the last one.
        case lost
        /// Another one, on this connection. An earlier one may have run.
        case more
        /// The receipt that would stop a second dispatch may be gone. So this is
        /// never sent again. Only the state can still show what became of it.
        case doubtful
    }

    private struct Sent {
        var by: ActorID
        var command: Command
        var copies = Copies.one
        /// What the host answered, and the last event that it knew of. The
        /// answer counts once the replica has all events up to there, because
        /// they can still contradict it.
        var answer: (sequence: UInt64, outcome: Outcome)?
    }

    /// The oldest first.
    private var sent: [Sent] = []
    private var done: [Settled] = []
    /// The IDs of all commands so far. An answer names only the ID and can come
    /// late, so none is good for a second command.
    private var used: Set<CommandID> = []

    /// Changes nothing and returns false if the ID was used before, here or as
    /// `state` shows it.
    mutating func add(_ command: Command, by actor: ActorID, in state: SessionState) -> Bool {
        guard state.shown(command.id, by: actor) == nil, used.insert(command.id).inserted else { return false }
        sent.append(Sent(by: actor, command: command))
        return true
    }

    var unsettled: [Command] { sent.map(\.command) }

    mutating func forget(_ id: CommandID) -> Command? {
        guard let index = sent.firstIndex(where: { $0.command.id == id }) else { return nil }
        return sent.remove(at: index).command
    }

    /// The host's answer, given when it had the events up to `sequence`.
    mutating func answered(_ id: CommandID, at sequence: UInt64, _ outcome: Outcome) {
        guard let index = sent.firstIndex(where: { $0.command.id == id }) else { return }
        // A refusal speaks only for the copy that it answers. Another one may have run.
        if case .refused = outcome, sent[index].copies != .one {
            sent[index].copies = .doubtful
        } else {
            sent[index].answer = (sequence, outcome)
        }
    }

    /// The host does not have the position that the client named. It may have
    /// lost the receipts too, and nothing that it has said about a command
    /// counts any more.
    mutating func doubt() {
        for index in sent.indices {
            sent[index].copies = .doubtful
            sent[index].answer = nil
        }
    }

    mutating func disconnected() {
        for index in sent.indices where sent[index].copies != .doubtful {
            sent[index].copies = .lost
        }
    }

    /// Nothing more comes from this host.
    mutating func giveUp() {
        done += sent.map { Settled(command: $0.command, outcome: nil) }
        sent = []
    }

    /// `state` has the events up to `applied`. `isAll` says that the host has
    /// committed no others.
    mutating func compare(_ state: SessionState, applied: UInt64, isAll: Bool) {
        var open: [Sent] = []
        for one in sent {
            let outcome: Outcome?
            if state.shown(one.command.id, by: one.by) == one.command.body {
                outcome = .accepted
            } else if let answer = one.answer, answer.sequence <= applied {
                // Nothing removes from the state what a command did. So the log
                // has gone back since an acceptance, or the replica could not
                // use the event.
                outcome = answer.outcome == .accepted ? nil : answer.outcome
            } else if one.copies == .doubtful && isAll {
                outcome = nil
            } else {
                open.append(one)
                continue
            }
            done.append(Settled(command: one.command, outcome: outcome))
        }
        sent = open
    }

    /// The host has the position that the client named after the connection was
    /// lost, so it has the receipts too.
    mutating func resend() -> [Command] {
        var again: [Command] = []
        for index in sent.indices where sent[index].copies == .lost && sent[index].answer == nil {
            sent[index].copies = .more
            again.append(sent[index].command)
        }
        return again
    }

    mutating func settled() -> [Settled] {
        defer { done = [] }
        return done
    }
}

extension SessionState {
    /// The command of `actor` with this ID that was accepted, as far as the
    /// state shows it. It need not be the one that this client made. A second
    /// window of the device is the same actor and may have used the ID for
    /// something else.
    fileprivate func shown(_ id: CommandID, by actor: ActorID) -> CommandBody? {
        if let item = items.first(where: { $0.by == actor && $0.command == id }) {
            return .submit(Submit(text: item.text))
        }
        for request in requests {
            if let decision = request.decision, decision.by == actor, decision.command == id {
                return .decide(
                    Decide(
                        request: request.id, revision: request.revision, digest: request.digest,
                        answer: decision.answer))
            }
        }
        let turn = turns.first { turn in turn.interrupts.contains { $0.by == actor && $0.command == id } }
        return turn.map { .interrupt(Interrupt(turn: $0.id)) }
    }
}
