// The canonical projection and the rules for available actions: a port of
// crates/zrig-core/src/project.rs. The shared golden fixtures define equality.

extension SessionState {
    /// Apply the next event. One that cannot be decoded or applied changes
    /// nothing except `unsupported`.
    public mutating func apply(_ event: Event) {
        if let body = EventBody(event), apply(body, at: event.cursor.sequence) { return }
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
    private mutating func apply(_ body: EventBody, at sequence: UInt64) -> Bool {
        switch body {
        case .sessionCreated(let e):
            guard sequence == 1 else { return false }
            title = e.title
        case .unchanged:
            break
        case .historyLost:
            // A revocation may be among the lost events.
            actors = []
        case .actorAdmitted(let e):
            if let index = actors.firstIndex(where: { $0.id == e.actor }) {
                guard !actors[index].revoked else { return false }
                actors[index].label = e.label
                actors[index].can = e.can
            } else {
                actors.append(SessionActor(id: e.actor, label: e.label, can: e.can, revoked: false))
            }
        case .actorRevoked(let e):
            guard let index = actors.firstIndex(where: { $0.id == e.actor }) else { return false }
            actors[index].revoked = true
        case .runStarting(let e):
            if let run { guard run.status == .ended, e.run > run.id else { return false } }
            run = Run(id: e.run, label: e.label, status: .starting, capabilities: [:])
        case .runReady(let e):
            guard isLive(run: e.run) else { return false }
            run?.status = .ready
            run?.capabilities = e.capabilities
        case .runEnded(let e):
            guard isLive(run: e.run) else { return false }
            run?.status = .ended
            run?.reason = e.reason
            run?.exitCode = e.exit_code
            run?.detail = e.detail
        case .turnStarted(let e):
            guard !turns.contains(where: { $0.id == e.turn }) else { return false }
            turns.append(Turn(id: e.turn, run: e.run))
        case .turnEnded(let e):
            guard let index = activeTurn(e.turn) else { return false }
            turns[index].outcome = e.outcome
            turns[index].detail = e.detail
        case .interruptRequested(let e):
            guard let index = activeTurn(e.turn) else { return false }
            turns[index].interrupt = InterruptState(by: e.by, command: e.command)
        case .itemAdded(let e):
            guard !items.contains(where: { $0.id == e.item }), hasTurn(e.turn) else { return false }
            items.append(
                Item(
                    id: e.item, sequence: sequence, turn: e.turn, kind: e.kind, text: e.text,
                    operation: e.operation, outcome: e.outcome, by: e.by, command: e.command))
        case .itemDelta(let e):
            guard let index = openItem(e.item) else { return false }
            items[index].text.append(e.text)
        case .itemEnded(let e):
            guard let index = openItem(e.item) else { return false }
            items[index].outcome = e.outcome
            items[index].exitCode = e.exit_code
            if let text = e.text { items[index].text = text }
        case .requestOpened(let e):
            guard hasTurn(e.turn) else { return false }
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
            guard let index = pendingRequest(e.request, revision: e.revision) else { return false }
            requests[index].status = .decided
            requests[index].decision = Decision(answer: e.answer, by: e.by, command: e.command)
        case .requestWithdrawn(let e):
            guard let index = pendingRequest(e.request, revision: e.revision) else { return false }
            requests[index].status = .withdrawn
            requests[index].reason = e.reason
        case .dispatchIntended(let e):
            // A later attempt may only replace one whose outcome is known.
            return updateDispatch(e.target) { slot in
                guard slot == nil || slot?.status == .refused else { return false }
                slot = DispatchState(id: e.dispatch, status: .pending)
                return true
            }
        case .dispatchUpdated(let e):
            guard hasTurn(e.turn) else { return false }
            let updated = updateDispatch(e.target) { slot in
                guard let current = slot, current.id == e.dispatch else { return false }
                let allowed =
                    switch current.status {
                    case .pending: e.status != .pending
                    // An uncertain dispatch can still be reconciled.
                    case .sent, .unresolved: e.status == .acknowledged || e.status == .refused
                    case .acknowledged, .refused: false
                    }
                guard allowed else { return false }
                slot?.status = e.status
                slot?.detail = e.detail
                return true
            }
            guard updated else { return false }
            if case .item(let id) = e.target, let turn = e.turn,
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

    private func activeTurn(_ id: TurnID) -> Int? {
        turns.lastIndex { $0.id == id }.flatMap { turns[$0].outcome == nil ? $0 : nil }
    }

    private func openItem(_ id: ItemID) -> Int? {
        items.lastIndex { $0.id == id }.flatMap { items[$0].outcome == nil ? $0 : nil }
    }

    private func pendingRequest(_ id: RequestID, revision: UInt64) -> Int? {
        requests.lastIndex { $0.id == id }.flatMap {
            requests[$0].status == .pending && requests[$0].revision == revision ? $0 : nil
        }
    }

    private mutating func updateDispatch(
        _ target: Target, _ change: (inout DispatchState?) -> Bool
    ) -> Bool {
        switch target {
        case .item(let id):
            guard let index = items.lastIndex(where: { $0.id == id }) else { return false }
            return change(&items[index].dispatch)
        case .request(let id):
            guard let index = requests.lastIndex(where: { $0.id == id }),
                requests[index].decision != nil
            else { return false }
            return change(&requests[index].decision!.dispatch)
        case .turn(let id):
            guard let index = turns.lastIndex(where: { $0.id == id }), turns[index].interrupt != nil
            else { return false }
            return change(&turns[index].interrupt!.dispatch)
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

    private func blockActor(_ id: ActorID, _ kind: CommandKind) -> Reason? {
        guard let actor = actors.first(where: { $0.id == id && !$0.revoked }) else {
            return .notAdmitted
        }
        guard actor.can.contains(kind) else { return .notPermitted }
        // What an unknown required event changed cannot be known.
        if unsupported.contains(where: { !$0.skippable }) { return .unsupportedEvent }
        return nil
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
        guard run?.capabilities["interrupt"] == .supported else { return .unsupported }
        guard let interrupt = turn.interrupt else { return nil }
        // Only a failed interrupt can be asked for again.
        switch interrupt.dispatch?.status {
        case .refused, .unresolved: return nil
        default: return .alreadyRequested
        }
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
        if let id = request.turn, let turn = turns.last(where: { $0.id == id }) {
            // A refused interrupt left the turn as it was.
            if turn.interrupt != nil && turn.interrupt?.dispatch?.status != .refused { return .interrupted }
            if turn.outcome != nil { return .turnEnded }
        }
        guard run?.status == .ready else { return .notReady }
        switch request.ask {
        case .approval(let approval):
            guard approval.isActionable else { return .expandsAccess }
            let canAllow = approval.options.contains { $0.effect == .allow && approval.offers($0) }
            return canAllow ? nil : .notAnswerable
        case .question(let questions):
            let answerable = !questions.isEmpty && questions.allSatisfy { !$0.secret }
            return answerable ? nil : .notAnswerable
        }
    }
}
