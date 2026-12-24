/// The typed body of every event this version knows.
enum EventBody {
    case sessionCreated(SessionCreated)
    case sessionRestarted
    case commandRecorded(CommandRecorded)
    case historyLost
    case actorAdmitted(ActorAdmitted)
    case actorRevoked(ActorRevoked)
    case actorFenced(ActorFenced)
    case runStarting(RunStarting)
    case runDelayed(RunDelayed)
    case runReady(RunReady)
    case runEnded(RunEnded)
    case turnStarted(TurnStarted)
    case turnEnded(TurnEnded)
    case usageReported(UsageReported)
    case itemAdded(ItemAdded)
    case itemDelta(ItemDelta)
    case itemEnded(ItemEnded)
    case requestOpened(RequestOpened)
    case requestDecided(RequestDecided)
    case requestWithdrawn(RequestWithdrawn)
    case interruptRequested(InterruptRequested)
    case interruptDelayed(InterruptDelayed)
    case dispatchIntended(DispatchIntended)
    case dispatchUpdated(DispatchUpdated)

    /// Nil when the schema or kind is unknown or the body does not fit it.
    init?(_ event: Event) {
        guard event.schema == 0 else { return nil }
        func body<T: Decodable>(_ type: T.Type) -> T? { try? event.body.decode(type) }
        let decoded: EventBody? =
            switch event.kind {
            case "session.created": body(SessionCreated.self).map { .sessionCreated($0) }
            case "session.restarted": body(SessionRestarted.self).map { _ in .sessionRestarted }
            case "history.lost": body(HistoryLost.self).map { _ in .historyLost }
            case "command.recorded": body(CommandRecorded.self).map { .commandRecorded($0) }
            case "actor.admitted": body(ActorAdmitted.self).map { .actorAdmitted($0) }
            case "actor.revoked": body(ActorRevoked.self).map { .actorRevoked($0) }
            case "actor.fenced": body(ActorFenced.self).map { .actorFenced($0) }
            case "run.starting": body(RunStarting.self).map { .runStarting($0) }
            case "run.delayed": body(RunDelayed.self).map { .runDelayed($0) }
            case "run.ready": body(RunReady.self).map { .runReady($0) }
            case "run.ended": body(RunEnded.self).map { .runEnded($0) }
            case "turn.started": body(TurnStarted.self).map { .turnStarted($0) }
            case "turn.ended": body(TurnEnded.self).map { .turnEnded($0) }
            case "usage.reported": body(UsageReported.self).map { .usageReported($0) }
            case "item.added": body(ItemAdded.self).map { .itemAdded($0) }
            case "item.delta": body(ItemDelta.self).map { .itemDelta($0) }
            case "item.ended": body(ItemEnded.self).map { .itemEnded($0) }
            case "request.opened": body(RequestOpened.self).map { .requestOpened($0) }
            case "request.decided": body(RequestDecided.self).map { .requestDecided($0) }
            case "request.withdrawn": body(RequestWithdrawn.self).map { .requestWithdrawn($0) }
            case "interrupt.requested": body(InterruptRequested.self).map { .interruptRequested($0) }
            case "interrupt.delayed": body(InterruptDelayed.self).map { .interruptDelayed($0) }
            case "dispatch.intended": body(DispatchIntended.self).map { .dispatchIntended($0) }
            case "dispatch.updated": body(DispatchUpdated.self).map { .dispatchUpdated($0) }
            default: nil
            }
        guard let decoded else { return nil }
        self = decoded
    }
}

struct SessionCreated: Decodable { var title: WireString? }

/// Has no members, but the body must still be an object.
struct SessionRestarted: Decodable {
    private enum Keys: CodingKey {}
    init(from decoder: any Decoder) throws { _ = try decoder.container(keyedBy: Keys.self) }
}

struct HistoryLost: Decodable {
    private enum Keys: CodingKey {}
    init(from decoder: any Decoder) throws { _ = try decoder.container(keyedBy: Keys.self) }
}

struct CommandRecorded: Decodable {
    var actor: ActorID
    var command: CommandID
    var digest: WireString
    var outcome: Outcome
}

struct ActorAdmitted: Decodable {
    var actor: ActorID
    var label: WireString
    var can: [CommandKind]
}

struct ActorRevoked: Decodable { var actor: ActorID }

struct ActorFenced: Decodable { var actor: ActorID }

struct RunStarting: Decodable {
    var run: UInt64
    var label: WireString
    var directory: WireString?
    var mode: RunMode?
    /// Nil means false, here and in `RunReady`.
    var continues: Bool?
}

struct RunDelayed: Decodable { var run: UInt64 }

struct RunReady: Decodable {
    var run: UInt64
    var capabilities: [String: Support]
    var sandbox: Sandbox?
    var approver: Approver?
    var provider: RunProvider?
    var continues: Bool?
}

struct RunEnded: Decodable {
    var run: UInt64
    var reason: RunEnd
    var exit_code: Int64?
    var detail: WireString?
}

struct TurnStarted: Decodable {
    var turn: TurnID
    var run: UInt64
}

struct TurnEnded: Decodable {
    var turn: TurnID
    var outcome: TurnOutcome
    var detail: WireString?
}

/// The turn's total so far, and not what came on top.
struct UsageReported: Decodable {
    var turn: TurnID
    var usage: Usage
}

struct ItemAdded: Decodable {
    var item: ItemID
    var turn: TurnID?
    var kind: ItemKind
    var text: WireString
    var operation: ToolOperation?
    var outcome: ItemOutcome?
    var resets_at: UInt64?
    var by: ActorID?
    var command: CommandID?
}

struct ItemDelta: Decodable {
    var item: ItemID
    var text: WireString
}

struct ItemEnded: Decodable {
    var item: ItemID
    var outcome: ItemOutcome
    var stopped_by: StoppedBy?
    var text: WireString?
    var exit_code: Int64?
}

struct RequestOpened: Decodable {
    var request: RequestID
    var revision: UInt64
    var turn: TurnID?
    var item: ItemID?
    var ask: Ask
    var digest: WireString
}

struct RequestDecided: Decodable {
    var request: RequestID
    var revision: UInt64
    var answer: Answer
    var by: ActorID
    var command: CommandID
}

struct RequestWithdrawn: Decodable {
    var request: RequestID
    var revision: UInt64
    var reason: WithdrawReason
}

struct InterruptDelayed: Decodable {
    var turn: TurnID
    var dispatch: DispatchID
}

struct InterruptRequested: Decodable {
    var turn: TurnID
    var by: ActorID
    var command: CommandID
}

/// What a dispatch acts on: `{"item": …}`, `{"request": …}` or `{"turn": …}`.
enum Target: Decodable {
    case item(ItemID)
    case request(RequestID)
    case turn(TurnID)

    private enum Keys: String, CodingKey { case item, request, turn }

    init(from decoder: any Decoder) throws {
        let body = try decoder.container(keyedBy: Keys.self)
        guard body.allKeys.count == 1, let key = body.allKeys.first else {
            throw DecodingError.dataCorrupted(
                .init(codingPath: decoder.codingPath, debugDescription: "not one target"))
        }
        switch key {
        case .item: self = .item(try body.decode(ItemID.self, forKey: key))
        case .request: self = .request(try body.decode(RequestID.self, forKey: key))
        case .turn: self = .turn(try body.decode(TurnID.self, forKey: key))
        }
    }
}

struct DispatchIntended: Decodable {
    var dispatch: DispatchID
    var command: CommandID
    var run: UInt64
    var target: Target
}

struct DispatchUpdated: Decodable {
    var dispatch: DispatchID
    var target: Target
    var status: DispatchStatus
    var detail: WireString?
    var turn: TurnID?
}
