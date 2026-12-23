//! The first demonstration without its two real views: the host with the real session
//! logic, the bridge and the scripted provider in a process of its own.

#[path = "support/scripted.rs"]
mod scripted;
mod support;

use std::path::PathBuf;
use std::time::Duration;

use scripted::Scripted;
use support::actor;
use support::running::{KEY, Remote, Seen, random_ids};
use tokio::time::timeout;
use zrig_client::connect::Target;
use zrig_core::{Session, Sync};
use zrig_host::host::{Host, Input, Limits};
use zrig_host::process::{Hosted, Setup};
use zrig_host::run;
use zrig_proto::*;
use zrig_provider::{ApprovalPosture, OpenSession};
use zrig_store::FsDisk;

const PACE: Duration = Duration::from_millis(60);
const HELPER: [&str; 4] = ["--ignored", "--exact", "--nocapture", "the_provider"];

/// Not a test of its own. The others start copies of this program as the provider.
#[test]
#[ignore = "helper process"]
fn the_provider() {
    let record = PathBuf::from(std::env::var_os("ZRIG_TEST_RECORD").unwrap());
    let code = scripted::play(scripted::plan(PACE), Some(record)).unwrap();
    std::process::exit(code);
}

fn item<'a>(state: &'a State, command: &str) -> Option<&'a Item> {
    state.items.iter().find(|item| {
        matches!(&item.operation, Some(Operation::Command { command: is, .. }) if is == command)
    })
}

fn decide(state: &State, wanted: Effect) -> CommandBody {
    let request = &state.requests[0];
    let Ask::Approval { options, .. } = &request.ask else {
        panic!("{request:?}");
    };
    let option = options.iter().find(|option| option.effect == wanted);
    CommandBody::Decide(Decide {
        request: request.id.clone(),
        revision: request.revision,
        digest: request.digest.clone(),
        answer: Answer::Option {
            option: option.unwrap().id.clone(),
        },
    })
}

/// RIG-SES-001, RIG-SES-002, RIG-CMD-002.
#[tokio::test]
async fn a_phone_leaves_during_a_command_and_answers_after_it_has_come_back() {
    for (effect, outcome) in [
        (Effect::Allow, ItemOutcome::Completed),
        (Effect::Deny, ItemOutcome::Declined),
    ] {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("s");
        let record = root.path().join("record");
        let disk = FsDisk::open(&directory).unwrap();
        let mut host: Host<Session, _> =
            Host::open(disk, random_ids(), Limits::default(), 1000).unwrap();
        let admit = Input::Admit {
            actor: actor("phone"),
            label: "Phone".into(),
            can: vec![CommandKind::Submit, CommandKind::Decide],
            key: Some(KEY),
        };
        host.input(1000, admit).unwrap();
        host.commit().unwrap();
        let session = host.session().clone();
        let setup = Setup {
            provider: Scripted {
                program: std::env::current_exe().unwrap(),
                args: HELPER.map(Into::into).to_vec(),
                env: vec![("ZRIG_TEST_RECORD".into(), record.to_str().unwrap().into())],
            },
            bridge: zrig_bridge::Bridge::new,
            open: OpenSession {
                cwd: root.path().to_owned(),
                resume: None,
                approvals: ApprovalPosture::AskFirst,
                trusted_workspace: false,
            },
            label: "Scripted provider".into(),
            limits: run::Limits::default(),
        };
        let hosted = Hosted::start(host, &directory, true, setup).await.unwrap();
        let loopback = Target::Loopback {
            port: hosted.server().port().unwrap(),
            device: actor("phone"),
            key: KEY,
        };

        let mut terminal = Remote::attach(Target::local(&directory).unwrap(), session.clone());
        let mut phone = Remote::attach(loopback.clone(), session.clone());
        for view in [&mut terminal, &mut phone] {
            view.until("a provider that is ready", |replica, _| {
                let run = replica.state().run.as_ref();
                run.is_some_and(|run| run.status == RunStatus::Ready)
            })
            .await;
        }
        terminal.submit("c1", "Please install it.");
        phone
            .until("a running command", |replica, _| {
                item(replica.state(), "make test").is_some_and(|item| item.outcome.is_none())
            })
            .await;
        let had = phone.leave();
        let left_at = had.cursor().unwrap().sequence;
        // The command ends and the next one is asked for while the phone is away.
        terminal
            .until("a request", |replica, _| {
                !replica.state().requests.is_empty()
            })
            .await;
        let head = terminal
            .replica
            .as_ref()
            .unwrap()
            .cursor()
            .unwrap()
            .sequence;

        let mut phone = Remote::resume(loopback, had);
        let seen = phone
            .watch(|seen| {
                matches!(seen, Seen::Changed(replica)
                    if *replica.sync() == Sync::Live && replica.cursor().unwrap().sequence >= head)
            })
            .await;
        // It gets each missed event once and in order, not a new copy of the state.
        let mut cursors: Vec<u64> = seen
            .iter()
            .filter_map(|seen| match seen {
                Seen::Changed(replica) => Some(replica.cursor().unwrap().sequence),
                Seen::Result(_) => None,
            })
            .collect();
        cursors.dedup();
        assert!(head > left_at + 3, "{left_at} {head}");
        assert_eq!(cursors, (left_at..=head).collect::<Vec<_>>());

        let Some(Seen::Changed(replica)) = seen.into_iter().last() else {
            panic!("it saw no change");
        };
        let answer = decide(replica.state(), effect);
        phone.replica = Some(*replica);
        phone.commands.send(phone.command("c2", answer)).unwrap();
        for view in [&mut terminal, &mut phone] {
            view.until("the end of the turn", |replica, _| {
                let turn = replica.state().turns.last();
                turn.is_some_and(|turn| turn.outcome == Some(TurnOutcome::Completed))
            })
            .await;
        }
        let [on_terminal, on_phone] =
            [&terminal, &phone].map(|view| view.replica.as_ref().unwrap().state());
        assert_eq!(on_terminal, on_phone);
        let request = &on_terminal.requests[0];
        assert_eq!(request.decision.as_ref().unwrap().by, actor("phone"));
        let installed = item(on_terminal, "make install").unwrap();
        assert_eq!(installed.outcome, Some(outcome));
        assert_eq!(on_terminal.run.as_ref().unwrap().id, 1);

        timeout(Duration::from_secs(20), hosted.stop())
            .await
            .unwrap()
            .unwrap();
        // The provider counts one start, one message and one answer.
        let record = std::fs::read_to_string(record).unwrap();
        let count = |what: &str| record.lines().filter(|line| line.starts_with(what)).count();
        assert_eq!((count("started"), count("received ")), (1, 2), "{record}");
        assert_eq!(count("ran make test"), 1, "{record}");
        let ran = usize::from(effect == Effect::Allow);
        assert_eq!(count("ran make install"), ran, "{record}");
    }
}
