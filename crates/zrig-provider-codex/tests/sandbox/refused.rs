//! What an edit has done that was refused through the adapter, or interrupted.
//!
//! ```text
//! cargo test -p zrig-provider-codex --test sandbox -- --ignored refused
//! ```

use super::*;
use zrig_provider::{Answer as Reply, ItemEnd, OpId, Operation, Request, Subject, TurnEnd};

/// Each kind of change, all inside.
const INSIDE: &str = "*** Begin Patch\n*** Add File: new\n+new\n*** Update File: a\n@@\n-old\n+new\n\
                      *** Delete File: b\n*** Update File: c\n*** Move to: d\n@@\n-old\n+new\n\
                      *** End Patch\n";
/// The first file is inside and the second is not. Without asking first, Codex wrote the
/// first of two like these before the sandbox stopped it.
const THEN_OUTSIDE: &str = "*** Begin Patch\n*** Add File: new\n+new\n*** Add File: OUT/new\n\
                            +new\n*** End Patch\n";

/// Each way to say no that zrig has. To interrupt the turn instead of an answer is one.
#[derive(Clone, Copy, Debug, PartialEq)]
enum No {
    /// Every choice that allows nothing, in turn.
    Choice(usize),
    Withdraw,
    Interrupt,
}

/// The model's call for this patch.
fn call(patch: &str, from_a_script: bool) -> Value {
    if from_a_script {
        let patch = json!(patch);
        let code = format!("text(JSON.stringify(await tools.apply_patch({patch})))");
        json!({"type": "custom_tool_call", "call_id": "c1", "name": "exec", "input": code})
    } else {
        json!({"type": "custom_tool_call", "call_id": "c1", "name": "apply_patch", "input": patch})
    }
}

fn turn_ended(body: &Body) -> bool {
    matches!(body, Body::TurnEnded { .. })
}

/// How the change ended that this request was about.
fn end_of(request: &Request, events: &[Body]) -> Option<ItemEnd> {
    events.iter().find_map(|event| match event {
        Body::ItemEnded { item, end, .. } if Some(item) == request.item.as_ref() => Some(*end),
        _ => None,
    })
}

/// Every file below the case's workspace and the place outside, with its content.
fn files(case: &Case) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut folders = vec![case.work.clone(), case.outside.clone()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).expect("directory") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let content = fs::read(&path).expect("file");
                found.insert(path, content);
            }
        }
    }
    found
}

/// Lets the model ask for the patch, and says no. False if zrig has no such way.
fn is_refused(patch: &str, from_a_script: bool, no: No) -> bool {
    let what = format!("{no:?}, from a script: {from_a_script}, {patch}");
    let case = Case::new(Settings::AskFirst);
    for (folder, name) in [(&case.work, "a"), (&case.work, "b"), (&case.work, "c")] {
        fs::write(folder.join(name), "old\n").expect("file");
    }
    let before = files(&case);
    // Windows takes this kind of slash too, and a patch has no way to escape the other.
    let outside = case
        .outside
        .to_str()
        .expect("UTF-8 path")
        .replace('\\', "/");
    let patch = patch.replace("OUT", &outside);
    case.main([vec![call(&patch, from_a_script)]]);

    let codex = zrig_provider_codex::Codex::default();
    let mut adapted = Adapted::start(&case, &codex, &case.work);
    adapted.until(|body| matches!(body, Body::SessionReady { .. }));
    let submit = Operation::Submit { text: "go".into() };
    (adapted.connection).operate(OpId("submit".into()), submit, &mut adapted.out);
    let mut events: Vec<Body> = Vec::new();
    let mut requests: Vec<Request> = Vec::new();
    while !events.iter().any(turn_ended) {
        let more = adapted.until(|body| turn_ended(body) || matches!(body, Body::RequestOpened(_)));
        if let Some(Body::RequestOpened(request)) = more.last() {
            let approval = request.approval().expect("an approval");
            assert!(
                matches!(approval.subject, Subject::FileChange { .. }),
                "{what}"
            );
            assert_eq!(files(&case), before, "written before the answer: {what}");
            let mut refusing = approval.choices.iter().filter(|choice| !choice.allows);
            let request_id = request.id.clone();
            let operation = match no {
                No::Withdraw => Operation::Withdraw {
                    request: request_id,
                },
                No::Choice(at) => match refusing.nth(at) {
                    Some(choice) => Operation::Answer {
                        request: request_id,
                        answer: Reply::Choice(choice.id.clone()),
                    },
                    None => return false,
                },
                No::Interrupt => Operation::Interrupt {
                    turn: request.turn.clone().expect("a turn"),
                },
            };
            let op = OpId(format!("no-{}", requests.len()));
            (adapted.connection).operate(op, operation, &mut adapted.out);
            requests.push(request.clone());
        }
        events.extend(more);
    }
    assert_eq!(
        files(&case),
        before,
        "written by the end of the turn: {what}"
    );
    drop(adapted);
    assert_eq!(files(&case), before, "written by the end of Codex: {what}");
    assert_eq!(requests.len(), 1, "NOT CHECKED: {what} {events:?}");
    // Codex says so itself, unless the turn was stopped.
    let end = end_of(&requests[0], &events);
    assert_eq!(end, Some(ItemEnd::NotRun), "{what} {events:?}");
    true
}

fn every_no(patch: &str, from_a_script: bool) {
    assert!(is_refused(patch, from_a_script, No::Withdraw));
    assert!(is_refused(patch, from_a_script, No::Interrupt));
    let choices = (0..).take_while(|at| is_refused(patch, from_a_script, No::Choice(*at)));
    let choices = choices.count();
    println!("{choices} choices that refuse, to withdraw it, and to interrupt the turn");
    assert!(choices >= 1);
}

#[test]
#[ignore = "needs codex installed"]
fn rig_cmd_003_a_refused_edit_of_several_files_leaves_nothing() {
    every_no(INSIDE, false);
}

#[test]
#[ignore = "needs codex installed"]
fn rig_cmd_003_a_refused_edit_of_several_files_from_a_script_leaves_nothing() {
    every_no(INSIDE, true);
}

#[test]
#[ignore = "needs codex installed"]
fn rig_cmd_003_a_refused_edit_that_also_leads_outside_leaves_nothing() {
    every_no(THEN_OUTSIDE, false);
}

#[test]
#[ignore = "needs codex installed"]
fn rig_cmd_003_a_refused_edit_from_a_script_that_also_leads_outside_leaves_nothing() {
    every_no(THEN_OUTSIDE, true);
}

/// Allows a change of many files and interrupts the turn, at once or when the first file is
/// there. What it has written then stays, nothing comes after it, and nobody is told that
/// it did not run.
fn stops_where_it_is(from_a_script: bool, when_begun: bool) {
    const FILES: usize = 1500;
    let what = format!("from a script: {from_a_script}, when begun: {when_begun}");
    let case = Case::new(Settings::AskFirst);
    // Codex puts files of its own next to them for a moment.
    let folder = case.work.join("many");
    let written = || fs::read_dir(&folder).map_or(0, Iterator::count);
    let add = |at| format!("*** Add File: many/{at}\n+new\n");
    let adds: String = (0..FILES).map(add).collect();
    let patch = format!("*** Begin Patch\n{adds}*** End Patch\n");
    case.main([vec![call(&patch, from_a_script)]]);

    let codex = zrig_provider_codex::Codex::default();
    let mut adapted = Adapted::start(&case, &codex, &case.work);
    adapted.until(|body| matches!(body, Body::SessionReady { .. }));
    let submit = Operation::Submit { text: "go".into() };
    (adapted.connection).operate(OpId("submit".into()), submit, &mut adapted.out);
    let asked = adapted.until(|body| matches!(body, Body::RequestOpened(_)));
    let Some(Body::RequestOpened(request)) = asked.last() else {
        panic!("NOT CHECKED: {what} {asked:?}");
    };
    let mut choices = request.approval().expect("an approval").choices.iter();
    let yes = Operation::Answer {
        request: request.id.clone(),
        answer: Reply::Choice(choices.find(|c| c.allows).expect("a yes").id.clone()),
    };
    (adapted.connection).operate(OpId("yes".into()), yes, &mut adapted.out);
    // The answer goes out with the interrupt, or before it.
    if when_begun {
        adapted.until(|body| matches!(body, Body::RequestClosed { .. }));
        let since = Instant::now();
        while written() == 0 {
            assert!(
                since.elapsed() < Duration::from_secs(20),
                "NOT CHECKED: {what}"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    let turn = request.turn.clone().expect("a turn");
    let stop = Operation::Interrupt { turn };
    (adapted.connection).operate(OpId("stop".into()), stop, &mut adapted.out);
    let events = adapted.until(turn_ended);
    let so_far = written();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(written(), so_far, "it went on after its turn: {what}");
    drop(adapted);
    assert_eq!(written(), so_far, "it went on at the end of Codex: {what}");
    println!("{so_far} of {FILES} files, {what}");
    assert!(so_far < FILES, "NOT CHECKED: {what}");
    assert!(!when_begun || so_far > 0, "{what}");
    assert_eq!(
        end_of(request, &events),
        Some(ItemEnd::Ended),
        "{what} {events:?}"
    );
}

#[test]
#[ignore = "needs codex installed"]
fn rig_cmd_003_an_interrupted_edit_stops_where_it_is() {
    stops_where_it_is(false, true);
    stops_where_it_is(false, false);
}

#[test]
#[ignore = "needs codex installed"]
fn rig_cmd_003_an_interrupted_edit_from_a_script_stops_where_it_is() {
    stops_where_it_is(true, true);
    stops_where_it_is(true, false);
}

/// Codex answers a message before its turn begins, and refuses an interrupt until then. The
/// adapter waits for that. Several tries, because the turn can begin at once.
#[test]
#[ignore = "needs codex installed"]
fn rig_cmd_003_an_interrupt_right_after_a_message_ends_its_turn() {
    let begins = |body: &Body| matches!(body, Body::TurnStarted { .. });
    let mut waited = 0;
    for _ in 0..5 {
        let case = Case::new(Settings::AskFirst);
        let codex = zrig_provider_codex::Codex::default();
        case.main([vec![command("c1", "echo x > late.txt")]]);
        let mut adapted = Adapted::start(&case, &codex, &case.work);
        adapted.until(|body| matches!(body, Body::SessionReady { .. }));
        let submit = Operation::Submit { text: "go".into() };
        (adapted.connection).operate(OpId("submit".into()), submit, &mut adapted.out);
        let events = adapted.until(|body| matches!(body, Body::OpAcknowledged { .. }));
        let Some(Body::OpAcknowledged {
            turn: Some(turn), ..
        }) = events.last()
        else {
            panic!("no turn: {events:?}");
        };
        waited += u32::from(!events.iter().any(begins));
        let stop = Operation::Interrupt { turn: turn.clone() };
        (adapted.connection).operate(OpId("stop".into()), stop, &mut adapted.out);
        let events = adapted.until(turn_ended);
        let end = Some(&Body::TurnEnded {
            turn: turn.clone(),
            end: TurnEnd::Interrupted,
        });
        assert_eq!(events.last(), end, "{events:?}");
        let taken = |body: &Body| matches!(body, Body::OpAcknowledged { op, .. } if op.0 == "stop");
        assert!(events.iter().any(taken), "{events:?}");
        drop(adapted);
        assert!(!case.work.join("late.txt").exists(), "{events:?}");
    }
    println!("{waited} of 5 came before the turn began");
    assert!(waited > 0, "NOT CHECKED");
}
