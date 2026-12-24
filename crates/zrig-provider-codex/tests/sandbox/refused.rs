//! What an edit has done that was refused through the adapter.
//!
//! ```text
//! cargo test -p zrig-provider-codex --test sandbox -- --ignored refused
//! ```

use super::*;
use zrig_provider::{Answer as Reply, ItemEnd, OpId, Operation, Request, Subject};

/// Each kind of change, all inside.
const INSIDE: &str = "*** Begin Patch\n*** Add File: new\n+new\n*** Update File: a\n@@\n-old\n+new\n\
                      *** Delete File: b\n*** Update File: c\n*** Move to: d\n@@\n-old\n+new\n\
                      *** End Patch\n";
/// The first file is inside and the second is not. Without asking first, Codex wrote the
/// first of two like these before the sandbox stopped it.
const THEN_OUTSIDE: &str = "*** Begin Patch\n*** Add File: new\n+new\n*** Add File: OUT/new\n\
                            +new\n*** End Patch\n";

/// Each way to say no that zrig has.
#[derive(Clone, Copy, Debug, PartialEq)]
enum No {
    /// Every choice that allows nothing, in turn.
    Choice(usize),
    Withdraw,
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
    let call = if from_a_script {
        let code = format!(
            "text(JSON.stringify(await tools.apply_patch({})))",
            json!(patch)
        );
        json!({"type": "custom_tool_call", "call_id": "c1", "name": "exec", "input": code})
    } else {
        json!({"type": "custom_tool_call", "call_id": "c1", "name": "apply_patch", "input": patch})
    };
    case.main([vec![call]]);

    // Judged as on a tested host, so that this shows what Codex does on every system.
    let codex = zrig_provider_codex::Codex {
        host: TESTED_HOSTS[0].into(),
        ..Default::default()
    };
    let mut adapted = Adapted::start(&case, &codex, &case.work);
    adapted.until(|body| matches!(body, Body::SessionReady { .. }));
    let submit = Operation::Submit { text: "go".into() };
    (adapted.connection).operate(OpId("submit".into()), submit, &mut adapted.out);
    let mut events: Vec<Body> = Vec::new();
    let mut requests: Vec<Request> = Vec::new();
    let mut stops = false;
    let ended = |body: &Body| matches!(body, Body::TurnEnded { .. });
    while !events.iter().any(ended) {
        let more = adapted.until(|body| ended(body) || matches!(body, Body::RequestOpened(_)));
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
                    Some(choice) => {
                        stops = choice.ends_turn;
                        Operation::Answer {
                            request: request_id,
                            answer: Reply::Choice(choice.id.clone()),
                        }
                    }
                    None => return false,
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
    let end = events.iter().find_map(|event| match event {
        Body::ItemEnded { item, end, .. } if Some(item) == requests[0].item.as_ref() => Some(*end),
        _ => None,
    });
    // Codex doesn't say how a change ended if the answer also stops the turn.
    let expected = (!stops).then_some(ItemEnd::NotRun);
    assert_eq!(end, expected, "{what} {events:?}");
    true
}

fn every_no(patch: &str, from_a_script: bool) {
    assert!(is_refused(patch, from_a_script, No::Withdraw));
    let choices = (0..).take_while(|at| is_refused(patch, from_a_script, No::Choice(*at)));
    let choices = choices.count();
    println!("{choices} choices that refuse, and to withdraw it");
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
