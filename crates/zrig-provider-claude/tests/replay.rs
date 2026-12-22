//! Replays the synthetic traces in `fixtures/` without a live account.

use zrig_provider_claude::event::{Block, Event, Outcome, decode};
use zrig_provider_claude::framing::{Frame, LineFramer};
use zrig_provider_claude::signin;

const TRACES: &[&str] = &[
    include_str!("fixtures/two-turns.jsonl"),
    include_str!("fixtures/tools.jsonl"),
    include_str!("fixtures/interrupted.jsonl"),
    include_str!("fixtures/deferred-and-unknown.jsonl"),
];

fn read_in_chunks(bytes: &[u8], size: usize) -> Vec<Event> {
    let mut framer = LineFramer::default();
    let mut events = Vec::new();
    for chunk in bytes.chunks(size) {
        for frame in framer.push(chunk) {
            let Frame::Line(line) = frame else {
                panic!("oversized")
            };
            events.extend(decode(&line));
        }
    }
    assert_eq!(framer.finish(), None);
    events
}

fn read(trace: &str) -> Vec<Event> {
    read_in_chunks(trace.as_bytes(), trace.len())
}

fn turn_outcomes(events: &[Event]) -> Vec<Outcome> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::TurnEnd(end) => Some(end.outcome),
            _ => None,
        })
        .collect()
}

#[test]
fn rig_prv_003_events_split_across_reads_are_each_delivered_once() {
    for trace in TRACES {
        let whole: Vec<Event> = trace.lines().flat_map(|l| decode(l.as_bytes())).collect();
        for size in 1..=trace.len() {
            assert_eq!(
                read_in_chunks(trace.as_bytes(), size),
                whole,
                "chunk {size}"
            );
        }
    }
}

#[test]
fn rig_prv_003_message_boundaries_survive() {
    let events = read(TRACES[0]);
    let text: String = events
        .iter()
        .filter_map(|e| match e {
            Event::TextDelta { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(text, "ALPHA é");
    assert!(events.contains(&Event::MessageStart {
        message_id: "msg_synthetic_01".into()
    }));
    assert!(events.contains(&Event::MessageStop));
    // `init` repeats for the second turn with the same session.
    let sessions: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            Event::Init(init) => Some(init.session_id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[0], sessions[1]);
}

#[test]
fn rig_prv_003_tool_calls_outcomes_and_errors_are_kept() {
    let events = read(TRACES[1]);
    let message_ids: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            Event::Content { message_id, .. } => Some(message_id.as_str()),
            _ => None,
        })
        .collect();
    // One model message arrives as one event per block.
    assert_eq!(
        message_ids,
        ["msg_synthetic_02", "msg_synthetic_02", "msg_synthetic_03"]
    );
    assert!(events.iter().any(|e| matches!(
        e,
        Event::Content { block: Block::ToolUse { id, .. }, .. } if id == "toolu_synthetic_01"
    )));
    let results: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            Event::ToolResult {
                tool_use_id,
                is_error,
                ..
            } => Some((tool_use_id.as_str(), *is_error)),
            _ => None,
        })
        .collect();
    assert_eq!(
        results,
        [("toolu_synthetic_01", false), ("toolu_synthetic_02", true)]
    );
}

#[test]
fn rig_prv_001_interrupted_and_deferred_turns_are_distinct_from_failures() {
    let interrupted = read(TRACES[2]);
    assert_eq!(
        turn_outcomes(&interrupted),
        [Outcome::Interrupted, Outcome::Interrupted]
    );
    assert!(
        interrupted
            .iter()
            .any(|e| matches!(e, Event::ControlResponse { success: true, .. }))
    );
    assert_eq!(turn_outcomes(&read(TRACES[3])), [Outcome::Deferred]);
    assert_eq!(
        turn_outcomes(&read(TRACES[1])),
        [Outcome::Completed],
        "a denied tool does not fail the turn"
    );
}

#[test]
fn rig_evt_003_unknown_and_broken_lines_do_not_lose_later_events() {
    let events = read(TRACES[3]);
    let kinds: Vec<&str> = events
        .iter()
        .map(|e| match e {
            Event::Unknown { kind, .. } => kind.as_str(),
            Event::Malformed { .. } => "malformed",
            Event::TurnEnd(_) => "turn end",
            _ => "other",
        })
        .collect();
    assert_eq!(
        kinds,
        ["attachment", "malformed", "future_event", "turn end"]
    );
    assert!(matches!(&events[2], Event::Unknown { raw, .. } if raw["payload"]["kept"] == true));
}

#[test]
fn sign_in_state_drops_account_identity() {
    let state = signin::parse(include_bytes!("fixtures/auth-status.json")).unwrap();
    assert!(state.logged_in);
    assert_eq!(state.method, "claude.ai");
    let kept = format!("{state:?}");
    assert!(!kept.contains("example.invalid") && !kept.contains("Synthetic Org"));
}
