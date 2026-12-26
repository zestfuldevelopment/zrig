// The canonical projection and the rules for available actions: a port of
// crates/zrig-core/src/project.rs. The shared golden fixtures define equality.

extension SessionState {
    /// Apply the next event. One that cannot be decoded or applied changes
    /// nothing except `unsupported`.
    public mutating func apply(_ event: Event) {
        if let body = EventBody(event), apply(body, from: event) { return }
        recordUnsupported(event)
    }

    private mutating func recordUnsupported(_ event: Event) {
        let sequence = event.cursor.sequence
        if let index = unsupported.firstIndex(where: {
            $0.kind == WireString(event.kind) && $0.skippable == event.skippable
        }) {
            unsupported[index].count += 1
            unsupported[index].last = sequence
        } else {
            unsupported.append(
                Unsupported(
                    kind: WireString(event.kind), skippable: event.skippable, count: 1, first: sequence,
                    last: sequence))
        }
    }

    /// Checks everything before it changes anything. False leaves no trace.
    private mutating func apply(_ body: EventBody, from event: Event) -> Bool {
        let sequence = event.cursor.sequence
        switch body {
        case .sessionCreated(let e):
            guard sequence == 1 else { return false }
            title = e.title
        case .sessionRestarted:
            break
        case .commandRecorded(let e):
            // One that contradicts the log stops all actions.
            switch e.outcome {
            case .accepted: return cause(of: e.command) == e.actor
            case .rejected: return cause(of: e.command) == nil
            case .refused: return false
            }
        case .historyLost:
            // A revocation may be among the lost events.
            actors = []
            historyLost = sequence
        case .actorAdmitted(let e):
            if let index = actors.firstIndex(where: { $0.id == e.actor }) {
                guard !actors[index].revoked else { return false }
                actors[index].label = e.label
                actors[index].can = e.can
            } else {
                actors.append(
                    SessionActor(id: e.actor, label: e.label, can: e.can, revoked: false, fence: event.id))
            }
        case .actorRevoked(let e):
            guard let index = actors.firstIndex(where: { $0.id == e.actor }) else { return false }
            actors[index].revoked = true
        case .actorFenced(let e):
            guard let index = actors.firstIndex(where: { $0.id == e.actor }) else { return false }
            actors[index].fence = event.id
        case .runStarting(let e):
            if let run { guard run.status == .ended, e.run > run.id else { return false } }
            let continues = e.continues == true
            // Notices and limits are no part of the conversation that a provider keeps.
            let said = items.contains { $0.kind != .notice && $0.kind != .limit }
            if !continues, said || !requests.isEmpty { freshStart = sequence }
            run = Run(
                id: e.run, label: e.label, status: .starting, directory: e.directory, mode: e.mode,
                continues: continues ? Continues(since: sequence, confirmed: false) : nil,
                capabilities: [:])
        case .runDelayed(let e):
            guard isLive(run: e.run), run?.status == .starting else { return false }
            run?.delayed = true
        case .runReady(let e):
            guard isLive(run: e.run), run?.continues != nil || e.continues != true else { return false }
            run?.continues?.confirmed = e.continues == true
            run?.status = .ready
            run?.delayed = nil
            run?.capabilities = e.capabilities
            run?.sandbox = e.sandbox
            run?.approver = e.approver
            run?.provider = e.provider
        case .runEnded(let e):
            guard isLive(run: e.run) else { return false }
            run?.status = .ended
            run?.delayed = nil
            run?.reason = e.reason
            run?.exitCode = e.exit_code
            run?.detail = e.detail
            closeRun()
        case .turnStarted(let e):
            guard isLive(run: e.run) else { return false }
            guard !turns.contains(where: { $0.id == e.turn }) else { return false }
            turns.append(Turn(id: e.turn, run: e.run))
        case .turnEnded(let e):
            guard let index = turns.lastIndex(where: { $0.id == e.turn }) else { return false }
            if let outcome = turns[index].outcome { return outcome == e.outcome }
            turns[index].outcome = e.outcome
            turns[index].detail = e.detail
            withdrawRequests(of: e.turn, .turnEnded)
        case .usageReported(let e):
            guard let index = turns.lastIndex(where: { $0.id == e.turn }) else { return false }
            turns[index].usage = e.usage
        case .interruptRequested(let e):
            guard let index = turns.lastIndex(where: { $0.id == e.turn }), turns[index].outcome == nil
            else { return false }
            turns[index].interrupts.append(InterruptState(by: e.by, command: e.command))
            withdrawRequests(of: e.turn, .interrupted)
        case .interruptDelayed(let e):
            guard let index = turns.lastIndex(where: { $0.id == e.turn }), turns[index].outcome == nil,
                let attempt = turns[index].interrupts.firstIndex(where: { $0.dispatch?.id == e.dispatch }),
                turns[index].interrupts[attempt].dispatch?.status != .refused
            else { return false }
            turns[index].interrupts[attempt].delayed = true
        case .itemAdded(let e):
            guard !items.contains(where: { $0.id == e.item }), hasTurn(e.turn) else { return false }
            items.append(
                Item(
                    id: e.item, sequence: sequence, turn: e.turn, kind: e.kind, text: e.text,
                    operation: e.operation, outcome: e.outcome, resetsAt: e.resets_at, by: e.by,
                    command: e.command))
        case .itemDelta(let e):
            guard let index = openItem(e.item) else { return false }
            items[index].text.append(e.text)
        case .itemEnded(let e):
            guard let index = items.lastIndex(where: { $0.id == e.item }) else { return false }
            if let outcome = items[index].outcome { return outcome == e.outcome }
            items[index].outcome = e.outcome
            items[index].stoppedBy = e.stopped_by
            items[index].exitCode = e.exit_code
            if let text = e.text { items[index].text = text }
        case .requestOpened(let e):
            // The end of a run withdraws every request, so a pending one always
            // belongs to the live run.
            guard let run, run.status != .ended, hasTurn(e.turn) else { return false }
            if let index = requests.lastIndex(where: { $0.id == e.request }) {
                guard requests[index].status == .pending, e.revision == requests[index].revision &+ 1
                else { return false }
                requests[index].revision = e.revision
                requests[index].turn = e.turn
                requests[index].item = e.item
                requests[index].ask = e.ask
                requests[index].digest = e.digest
            } else {
                guard e.revision == 1 else { return false }
                requests.append(
                    SessionRequest(
                        id: e.request, revision: e.revision, sequence: sequence, turn: e.turn,
                        item: e.item, ask: e.ask, digest: e.digest, status: .pending))
            }
        case .requestDecided(let e):
            guard let index = requests.lastIndex(where: { $0.id == e.request }),
                requests[index].status == .pending, requests[index].revision == e.revision
            else { return false }
            requests[index].status = .decided
            requests[index].decision = Decision(answer: e.answer, by: e.by, command: e.command)
        case .requestWithdrawn(let e):
            guard let index = requests.lastIndex(where: { $0.id == e.request }),
                requests[index].status != .decided, requests[index].revision == e.revision
            else { return false }
            withdraw(index, e.reason)
        case .dispatchIntended(let e):
            guard isLive(run: e.run) else { return false }
            return intend(DispatchState(id: e.dispatch, status: .pending), for: e.target, by: e.command)
        case .dispatchUpdated(let e):
            guard hasTurn(e.turn),
                let found = updateDispatch(
                    e.target, e.dispatch,
                    { dispatch in
                        // The same news twice changes nothing.
                        if dispatch.status == e.status { return .unchanged }
                        guard dispatch.status.canBecome(e.status) else { return .refused }
                        dispatch.status = e.status
                        dispatch.detail = e.detail
                        return .changed
                    })
            else { return false }
            guard found != .refused else { return false }
            if found == .changed, case .item(let id) = e.target, let turn = e.turn,
                let index = items.lastIndex(where: { $0.id == id })
            {
                items[index].turn = turn
            }
        }
        return true
    }

    private func hasTurn(_ id: TurnID?) -> Bool {
        guard let id else { return true }
        return turns.contains { $0.id == id }
    }

    private func isLive(run id: UInt64) -> Bool {
        run?.id == id && run?.status != .ended
    }

    private func openItem(_ id: ItemID) -> Int? {
        items.lastIndex { $0.id == id }.flatMap { items[$0].outcome == nil ? $0 : nil }
    }

    /// Does nothing to a request that has ended. The first reason stays.
    private mutating func withdraw(_ index: Int, _ reason: WithdrawReason) {
        guard requests[index].status == .pending else { return }
        requests[index].status = .withdrawn
        requests[index].reason = reason
    }

    private mutating func withdrawRequests(of turn: TurnID, _ reason: WithdrawReason) {
        for index in requests.indices where requests[index].turn == turn { withdraw(index, reason) }
    }

    /// Close what the run left open. Nothing can report on it any more.
    private mutating func closeRun() {
        // The turns that the end of the run cuts off.
        var active: Set<TurnID> = []
        for index in turns.indices {
            if turns[index].outcome == nil {
                turns[index].outcome = .lost
                active.insert(turns[index].id)
            }
            let turn = turns[index].id
            for attempt in turns[index].interrupts.indices {
                turns[index].interrupts[attempt].dispatch?.lose(turn: turn, active)
            }
        }
        for index in items.indices {
            if items[index].outcome == nil { items[index].outcome = .unresolved }
            let turn = items[index].turn
            items[index].dispatch?.lose(turn: turn, active)
        }
        for index in requests.indices {
            withdraw(index, .runEnded)
            let turn = requests[index].turn
            requests[index].decision?.dispatch?.lose(turn: turn, active)
        }
    }

    /// Who gave the command that led to a message, a decision or an interrupt.
    /// Nil when it led to nothing.
    private func cause(of command: CommandID) -> ActorID? {
        if let item = items.last(where: { $0.command == command }), let by = item.by { return by }
        if let decision = requests.reversed().lazy.compactMap(\.decision).first(where: { $0.command == command }) {
            return decision.by
        }
        return turns.reversed().lazy.flatMap { $0.interrupts.reversed() }.first { $0.command == command }?.by
    }

    /// Records the dispatch of what `command` did to `target`, once.
    private mutating func intend(_ dispatch: DispatchState, for target: Target, by command: CommandID) -> Bool {
        func set(_ slot: inout DispatchState?) -> Bool {
            guard slot == nil else { return false }
            slot = dispatch
            return true
        }
        switch target {
        case .item(let id):
            guard let index = items.lastIndex(where: { $0.id == id }), items[index].command == command
            else { return false }
            return set(&items[index].dispatch)
        case .request(let id):
            guard let index = requests.lastIndex(where: { $0.id == id }),
                requests[index].decision?.command == command
            else { return false }
            return set(&requests[index].decision!.dispatch)
        case .turn(let id):
            guard let index = turns.lastIndex(where: { $0.id == id }),
                let attempt = turns[index].interrupts.lastIndex(where: { $0.command == command })
            else { return false }
            return set(&turns[index].interrupts[attempt].dispatch)
        }
    }

    private enum Update { case changed, unchanged, refused }

    /// Nil when the target has no dispatch with this ID.
    private mutating func updateDispatch(
        _ target: Target, _ id: DispatchID, _ change: (inout DispatchState) -> Update
    ) -> Update? {
        switch target {
        case .item(let item):
            guard let index = items.lastIndex(where: { $0.id == item }), items[index].dispatch?.id == id
            else { return nil }
            return change(&items[index].dispatch!)
        case .request(let request):
            guard let index = requests.lastIndex(where: { $0.id == request }),
                requests[index].decision?.dispatch?.id == id
            else { return nil }
            return change(&requests[index].decision!.dispatch!)
        case .turn(let turn):
            guard let index = turns.lastIndex(where: { $0.id == turn }),
                let attempt = turns[index].interrupts.firstIndex(where: { $0.dispatch?.id == id })
            else { return nil }
            return change(&turns[index].interrupts[attempt].dispatch!)
        }
    }

    // MARK: - Available actions

    /// What `actor` can do in this state.
    public func controls(for actor: ActorID) -> Controls {
        controls { action in
            switch action {
            case .submit: blockSubmit(actor)
            case .interrupt(let turn): blockInterrupt(actor, turn)
            case .decide(let request, let revision): blockDecide(actor, request, revision)
            }
        }
    }

    /// Every action that could apply, sorted by whether `block` gives a reason.
    func controls(_ block: (SessionAction) -> Reason?) -> Controls {
        var candidates: [SessionAction] = [.submit]
        candidates += turns.filter { $0.outcome == nil }.map { .interrupt($0.id) }
        candidates += requests.filter { $0.status == .pending }.map {
            .decide($0.id, revision: $0.revision)
        }
        var controls = Controls()
        for action in candidates {
            if let reason = block(action) {
                controls.blocked.append(BlockedAction(action: action, reason: reason))
            } else {
                controls.actions.append(action)
            }
        }
        return controls
    }

    /// What an unknown required event changed cannot be known, so nothing is
    /// safe to offer.
    var isFrozen: Bool {
        unsupported.contains { !$0.skippable }
    }

    private func blockActor(_ id: ActorID, _ kind: CommandKind) -> Reason? {
        guard let actor = actors.first(where: { $0.id == id && !$0.revoked }) else {
            return .notAdmitted
        }
        guard actor.can.contains(kind) else { return .notPermitted }
        return isFrozen ? .unsupportedEvent : nil
    }

    private func blockSubmit(_ actor: ActorID) -> Reason? {
        if let reason = blockActor(actor, .submit) { return reason }
        guard run?.status == .ready else { return .notReady }
        let activeTurn = turns.contains { $0.outcome == nil }
        let undelivered = items.contains { $0.dispatch?.status == .pending }
        return activeTurn || undelivered ? .busy : nil
    }

    private func blockInterrupt(_ actor: ActorID, _ id: TurnID) -> Reason? {
        if let reason = blockActor(actor, .interrupt) { return reason }
        guard let turn = turns.last(where: { $0.id == id }) else { return .unknownTurn }
        if turn.outcome != nil { return .turnEnded }
        guard run?.status == .ready, run?.id == turn.run else { return .notReady }
        // This takes a clear no. If nobody has checked that it works, views say so.
        if run?.capabilities["interrupt"] == .unsupported { return .unsupported }
        // Only if every earlier attempt failed or takes long is there a reason for another.
        let another = turn.interrupts.allSatisfy {
            $0.delayed == true || $0.dispatch?.status == .refused || $0.dispatch?.status == .unresolved
        }
        return another ? nil : .alreadyRequested
    }

    private func blockDecide(_ actor: ActorID, _ id: RequestID, _ revision: UInt64) -> Reason? {
        if let reason = blockActor(actor, .decide) { return reason }
        guard let request = requests.last(where: { $0.id == id }) else { return .unknownRequest }
        switch request.status {
        case .decided: return .alreadyDecided
        case .withdrawn: return .withdrawn
        case .pending: break
        }
        if request.revision != revision { return .staleRevision }
        if let id = request.turn {
            guard let turn = turns.last(where: { $0.id == id }) else { return .unknownTurn }
            // A refused interrupt left the turn as it was.
            if !turn.interrupts.allSatisfy({ $0.dispatch?.status == .refused }) { return .interrupted }
            if turn.outcome != nil { return .turnEnded }
        }
        guard let run, run.status == .ready else { return .notReady }
        // First, because what was not read in full cannot be judged either.
        guard request.isUnderstood else { return .unsupportedRequest }
        return run.blocks(request.ask)
    }
}

extension Run {
    /// Why nobody can answer this at all, if so.
    fileprivate func blocks(_ ask: Ask) -> Reason? {
        let capability: String? =
            switch ask {
            case .question: "question"
            case .approval(let approval):
                switch approval.operation {
                case .command: "command_approval"
                case .fileChange: "file_change_approval"
                case .tool: nil
                }
            }
        // The request itself shows that the provider can ask, so this takes a
        // clear no.
        if let capability, capabilities[capability] == .unsupported { return .unsupported }
        switch ask {
        case .approval(let approval):
            // A newer host leaves this open because it knows what the value means. Nobody
            // can allow it here, but a no gives the provider nothing.
            if approval.access?.isNew == true && approval.options.contains(where: approval.offers) {
                return nil
            }
            guard approval.staysWithin(self) else { return .expandsAccess }
            let canAllow = approval.options.contains { $0.effect == .allow && approval.offers($0) }
            return canAllow ? nil : .notAnswerable
        case .question(let questions):
            let answerable = !questions.isEmpty
                && questions.allSatisfy { !$0.secret && ($0.freeText || !$0.options.isEmpty) }
            return answerable ? nil : .notAnswerable
        }
    }
}

extension Approval {
    /// Whether allowing this gives the provider no more access than `run` leaves
    /// it. A basis that does not fit the run's sandbox proves nothing: the
    /// sandbox may have changed since the request was opened.
    public func staysWithin(_ run: Run?) -> Bool {
        switch access {
        case Access.noSandbox?: run?.sandbox == .inactive
        case Access.noMarker?: run?.sandbox != .inactive
        case Access.probedCase?: run?.sandbox == .active
        default: access?.isWithin == true
        }
    }
}

extension DispatchState {
    /// `active` has the turns that the end of the run cut off. What was sent for
    /// a turn that ended before then is no longer in doubt.
    fileprivate mutating func lose(turn: TurnID?, _ active: Set<TurnID>) {
        let inDoubt = turn.map(active.contains) ?? true
        if status == .pending || (status == .sent && inDoubt) { status = .unresolved }
    }
}

extension DispatchStatus {
    /// What news about a dispatch may do to it.
    fileprivate func canBecome(_ next: DispatchStatus) -> Bool {
        switch self {
        case .pending: next != .pending
        case .sent: next == .closed || next == .acknowledged || next == .refused || next == .unresolved
        case .unresolved: next == .closed || next == .acknowledged || next == .refused
        case .closed: next == .acknowledged || next == .refused
        case .acknowledged, .refused: false
        }
    }
}
