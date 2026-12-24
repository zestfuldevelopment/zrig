//! RIG-AUTH-003 and RIG-REN-001: once a tool has ended, the request that was answered
//! about it is one sentence under its line. Where something could be lost that way, the
//! whole card stays.

mod common;

use std::time::Instant;

use common::*;
use zrig_terminal::zrig_core::proto::*;
use zrig_terminal::{Key, Plain};

const ONCE: &str = "You allowed this once.";
const CARD: &str = "approval request:";
const CLOSED: &str = "the provider closed the request";

/// An allowed command that the tool's line says has ended so.
fn done(outcome: Option<ItemOutcome>, option: &str, status: DispatchStatus) -> State {
    let mut state = decided(waiting(), option, "me", status);
    let mut tool = item("t1", 6, ItemKind::Tool, "");
    tool.operation = Some(command("rm -r build"));
    tool.outcome = outcome;
    state.items[1] = tool;
    state.requests[0].item = Some(id("t1"));
    state
}

fn allowed() -> State {
    done(Some(ItemOutcome::Completed), "once", DispatchStatus::Closed)
}

/// The screen's words, with the wrapping taken out.
fn words(state: State) -> String {
    let screen = app(state, (100, 40)).frame();
    let rows = screen.rows.iter().flat_map(|r| r.text.split_whitespace());
    rows.collect::<Vec<_>>().join(" ")
}

#[test]
fn rig_auth_003_an_answer_to_a_tool_that_has_ended_is_one_sentence() {
    let said = words(allowed());
    assert!(said.contains(&format!("rm -r build {ONCE}")), "{said}");
    for gone in [CARD, CLOSED, "The command deletes files", "answered by"] {
        assert!(!said.contains(gone), "{gone}: {said}");
    }
    for outcome in [
        ItemOutcome::Failed,
        ItemOutcome::Cancelled,
        ItemOutcome::NotRun,
    ] {
        let said = words(done(Some(outcome), "once", DispatchStatus::Acknowledged));
        assert!(said.contains(ONCE), "{said}");
    }
    // A denial that the tool's line bears out.
    let said = words(done(Some(ItemOutcome::NotRun), "no", DispatchStatus::Sent));
    assert!(said.contains("You denied this."), "{said}");
    assert!(!said.contains(CARD), "{said}");
    // Somebody else is named.
    let mut state = allowed();
    if let Some(decision) = &mut state.requests[0].decision {
        decision.by = id("phone");
    }
    let said = words(state);
    assert!(said.contains("‹Phone› allowed this once."), "{said}");
}

#[test]
fn rig_auth_003_the_card_stays_where_it_says_something_that_counts() {
    use DispatchStatus::*;
    let kept = |state: State, why: &str| {
        let said = words(state);
        assert!(said.contains(CARD), "{why}: {said}");
        assert!(!said.contains(ONCE), "{why}: {said}");
        assert!(!said.contains("You denied"), "{why}: {said}");
    };
    // How it ended is not known.
    for outcome in [
        None,
        Some(ItemOutcome::Ended),
        Some(ItemOutcome::Unresolved),
        Some(ItemOutcome::Other("paused".into())),
    ] {
        kept(done(outcome, "once", Closed), "the end");
    }
    // Something was done all the same.
    for outcome in [
        ItemOutcome::Completed,
        ItemOutcome::Failed,
        ItemOutcome::Cancelled,
    ] {
        kept(done(Some(outcome), "no", Closed), "denied");
    }
    // The provider may not have the answer.
    for status in [Pending, Refused, Unresolved] {
        kept(
            done(Some(ItemOutcome::Completed), "once", status),
            "the answer",
        );
    }
    // The tool's line does not show what was asked.
    let mut other = allowed();
    other.items[1].operation = Some(command("rm -r /"));
    kept(other, "another operation");
    let mut bare = allowed();
    bare.items[1].operation = None;
    kept(bare, "no operation");
}

#[test]
fn rig_ren_001_details_still_show_the_whole_card() {
    let mut app = app(allowed(), (100, 40));
    app.key(Key::Details, Instant::now());
    let said = screen_text(&app.frame());
    assert!(said.contains("approval request rev 1"), "{said}");
    assert!(said.contains("The command deletes files"), "{said}");
    assert!(said.contains(CLOSED), "{said}");
    assert!(!said.contains(ONCE), "{said}");
}

#[test]
fn rig_ren_001_plain_mode_says_the_sentence_for_what_was_done_before_it_looked() {
    let now = Instant::now();
    let mut printer = Plain::new(client(), 100);
    let mut rows = Vec::new();
    for frame in join(allowed()) {
        rows.extend(print(&mut printer, frame, now).0);
    }
    let said = rows.join("\n");
    assert!(said.contains(&format!("request 1: {ONCE}")), "{said}");
    assert!(!said.contains("The command deletes files"), "{said}");

    // While it runs, the card and what becomes of the answer are printed as they come.
    let mut printer = Plain::new(client(), 100);
    let mut rows = Vec::new();
    for frame in join(done(None, "once", DispatchStatus::Sent)) {
        rows.extend(print(&mut printer, frame, now).0);
    }
    let closed = done(None, "once", DispatchStatus::Closed);
    rows.extend(print(&mut printer, snapshot(21, closed), now).0);
    let said = rows.join("\n");
    assert!(said.contains("The command deletes files"), "{said}");
    assert!(said.contains(CLOSED), "{said}");
}

/// A command that zrig refused to have run, as the host records it.
fn refused(text: &str, outcome: Option<ItemOutcome>, access: Option<Access>) -> State {
    let mut state = done(outcome, "once", DispatchStatus::Closed);
    state.items[1].operation = Some(command(text));
    let request = &mut state.requests[0];
    request.ask = approval_of(command(text));
    request.status = RequestStatus::Withdrawn;
    request.decision = None;
    request.reason = Some(WithdrawReason::ExpandsAccess);
    if let Ask::Approval { access: given, .. } = &mut request.ask {
        *given = access;
    }
    state
}

/// RIG-AUTH-003: a refused command is its tool's line, whole, and one sentence.
#[test]
fn rig_auth_003_a_refused_command_is_one_sentence_under_its_line() {
    let long = format!("pip install {} --last", "package ".repeat(20));
    for (access, why) in [
        (None, "Refused: zrig"),
        (
            Some(Access::Expands),
            "Refused: this would give the provider more access",
        ),
    ] {
        let said = words(refused(&long, Some(ItemOutcome::NotRun), access));
        assert!(said.contains(why), "{said}");
        assert!(said.contains("--last"), "the command is cut: {said}");
        for gone in [CARD, "refused by the host", "host declines"] {
            assert!(!said.contains(gone), "{gone}: {said}");
        }
    }
    // The card stays where the tool's line does not say that nothing ran.
    for outcome in [
        None,
        Some(ItemOutcome::Completed),
        Some(ItemOutcome::Unresolved),
    ] {
        let said = words(refused("make", outcome, None));
        assert!(said.contains(CARD), "{said}");
        assert!(!said.contains("Refused:"), "{said}");
    }
    // And where its letters may be shown in another order than the one that runs.
    let turned = "mv \u{5d0} \u{5d1}";
    let said = words(refused(turned, Some(ItemOutcome::NotRun), None));
    assert!(said.contains(CARD), "{said}");
    // Details have the card.
    let mut app = app(refused("make", Some(ItemOutcome::NotRun), None), (100, 60));
    app.key(Key::Details, Instant::now());
    let said = screen_text(&app.frame());
    assert!(said.contains("approval request rev"), "{said}");
}
