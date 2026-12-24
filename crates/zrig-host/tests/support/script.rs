//! A stand-in provider that plays one short turn for every message: a tool with
//! output, an approval, then an answer that depends on the decision.

use std::sync::mpsc::Receiver;
use std::thread;
use std::time::Duration;

use super::stand_in::{Task, ready};
use zrig_host::host::Input;
use zrig_host::serve::Inputs;
use zrig_proto::*;

/// Plays until the host stops. It has a thread because sending to the host can
/// block, which the host's own thread must not.
pub fn play(effects: Receiver<Task>, inputs: Inputs<Vec<EventBody>>, pace: Duration) {
    thread::spawn(move || {
        let mut turn = 0;
        for effect in effects {
            let steps = match effect {
                Task::StartRun(_) => vec![ready()],
                Task::Dispatch(dispatch, target @ Target::Item(_), _) => {
                    turn += 1;
                    begin(turn, dispatch, target)
                }
                Task::Decline(_) => Vec::new(),
                Task::Dispatch(dispatch, target, answer) => finish(turn, dispatch, target, answer),
            };
            for step in steps {
                thread::sleep(pace);
                if !inputs.send(Input::Provider(step)) {
                    return;
                }
            }
        }
    });
}

fn turn_id(turn: u64) -> TurnId {
    TurnId::new(format!("turn-{turn}")).unwrap()
}

fn tool_id(turn: u64) -> ItemId {
    ItemId::new(format!("tool-{turn}")).unwrap()
}

fn operation(command: &str) -> Operation {
    Operation::Command {
        command: command.into(),
        directory: None,
    }
}

fn text(turn: u64, text: &str) -> EventBody {
    ItemDelta {
        item: tool_id(turn),
        text: text.into(),
    }
    .into()
}

fn acknowledged(dispatch: DispatchId, target: Target, turn: Option<TurnId>) -> EventBody {
    DispatchUpdated {
        dispatch,
        target,
        status: DispatchStatus::Acknowledged,
        detail: None,
        turn,
    }
    .into()
}

fn begin(turn: u64, dispatch: DispatchId, target: Target) -> Vec<Vec<EventBody>> {
    let id = turn_id(turn);
    let started = TurnStarted {
        turn: id.clone(),
        run: 1,
    };
    let tool = ItemAdded {
        item: tool_id(turn),
        turn: Some(id.clone()),
        kind: ItemKind::Tool,
        text: String::new(),
        operation: Some(operation("make")),
        outcome: None,
        resets_at: None,
        by: None,
        command: None,
    };
    let option = |id: &str, label: &str, effect| ApprovalOption {
        id: OptionId::new(id).unwrap(),
        label: label.into(),
        effect,
        scope: Scope::Once,
        ends_turn: false,
    };
    let ask = Ask::Approval {
        operation: operation("make install"),
        reason: Some("Stand-in request. Nothing is run.".into()),
        access: Some(Access::NoMarker),
        options: vec![
            option("yes", "Allow once", zrig_proto::Effect::Allow),
            option("no", "Deny", zrig_proto::Effect::Deny),
        ],
    };
    let request = RequestOpened {
        request: RequestId::new(format!("request-{turn}")).unwrap(),
        revision: 1,
        turn: Some(id.clone()),
        item: None,
        ask,
        digest: format!("digest-{turn}"),
    };
    vec![
        vec![
            started.into(),
            acknowledged(dispatch, target, Some(id)),
            tool.into(),
        ],
        vec![text(turn, "compiling\n")],
        vec![text(turn, "linking\n")],
        vec![request.into()],
    ]
}

fn finish(
    turn: u64,
    dispatch: DispatchId,
    target: Target,
    answer: Option<Answer>,
) -> Vec<Vec<EventBody>> {
    let allowed = matches!(answer, Some(Answer::Option { option }) if option.as_str() == "yes");
    let done = ItemEnded {
        item: tool_id(turn),
        outcome: ItemOutcome::Completed,
        stopped_by: None,
        text: None,
        exit_code: Some(0),
    };
    let said = ItemAdded {
        item: ItemId::new(format!("message-{turn}")).unwrap(),
        turn: Some(turn_id(turn)),
        kind: ItemKind::AgentMessage,
        text: if allowed {
            "Installed."
        } else {
            "Not installed."
        }
        .into(),
        operation: None,
        outcome: Some(ItemOutcome::Completed),
        resets_at: None,
        by: None,
        command: None,
    };
    let ended = TurnEnded {
        turn: turn_id(turn),
        outcome: TurnOutcome::Completed,
        detail: None,
    };
    vec![
        vec![acknowledged(dispatch, target, None)],
        vec![done.into(), said.into(), ended.into()],
    ]
}
