//! The commands for the sessions of a person's folders.

use std::env;
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};

use zrig_core::proto::{RequestStatus, State, WithdrawReason};

use crate::sessions::{Found, Session, is_wide, shown};
use crate::{Go, attach, background, providers, say_stopped};

fn refused(words: impl Into<String>) -> io::Error {
    io::Error::other(words.into())
}

fn name(folder: &Path) -> String {
    shown(folder, env::home_dir().as_deref())
}

/// How a person starts this session's provider.
fn provider_of(session: &Session) -> &str {
    &session.about.provider
}

/// Refuses a provider or a program that cannot be meant.
fn checked(go: &Go) -> io::Result<()> {
    let choices = providers::NAMES.join(", ");
    if let Some(provider) = &go.provider
        && !providers::NAMES.contains(&provider.as_str())
    {
        return Err(refused(format!(
            "there is no provider \"{provider}\". There is: {choices}"
        )));
    }
    if let Some(program) = &go.program
        && !(program.is_absolute() && program.is_file())
    {
        return Err(refused(format!(
            "--program needs the whole path of a file, and \"{}\" is none",
            program.display()
        )));
    }
    Ok(())
}

/// Goes to the current session of this folder. Only `--provider` makes one, and only if
/// there is none.
pub fn go(go: Go, plain: bool) -> io::Result<()> {
    checked(&go)?;
    let folder = env::current_dir()?;
    let sessions = background::sessions()?;
    let session = match (sessions.find(&folder)?, &go.provider) {
        (Found::Unreadable(why), _) => return Err(refused(why)),
        (Found::Session(session), _) => {
            keeps_its_provider(&session, go.provider.as_deref())?;
            session
        }
        (Found::Replaced(session), _) => {
            keeps_its_provider(&session, go.provider.as_deref())?;
            let question = format!(
                "{} is not the folder that this session was for: that one had the same name. \
                 Go on with the old session here?",
                name(&folder)
            );
            agreed(&question)?;
            if background::running(&session.directory) {
                return Err(must_stop(&session));
            }
            sessions.move_to(&session, &folder)?
        }
        (
            Found::Nothing {
                around,
                gone,
                unreadable,
            },
            None,
        ) => {
            let mut words = nothing_here(&folder, around.as_ref(), &gone);
            for why in unreadable {
                words += &format!("\nA session cannot be read. {why}");
            }
            return Err(refused(words));
        }
        (Found::Nothing { unreadable, .. }, Some(provider)) => {
            // Before anything is made.
            if let Some(why) = providers::missing(provider, go.program.as_deref(), &folder) {
                return Err(refused(why));
            }
            is_of_another_folder(&folder, &unreadable)?;
            not_by_accident(&folder)?;
            let session = sessions.make(&folder, provider, go.program.clone())?;
            // Somebody else may have been faster.
            keeps_its_provider(&session, Some(provider))?;
            session
        }
    };
    open(session, go, plain)
}

/// Makes another session for this folder, which is then the current one.
pub fn new(go: Go, plain: bool) -> io::Result<()> {
    let Some(provider) = go.provider.clone() else {
        let mut words = "with which provider?".to_owned();
        for provider in providers::NAMES {
            words += &format!("\n  zrig new --provider {provider}");
        }
        return Err(refused(words));
    };
    checked(&go)?;
    let folder = env::current_dir()?;
    let sessions = background::sessions()?;
    let before = match sessions.find(&folder)? {
        Found::Unreadable(why) => return Err(refused(why)),
        Found::Session(session) | Found::Replaced(session) => {
            if background::running(&session.directory) {
                return Err(must_stop(&session));
            }
            Some(session)
        }
        Found::Nothing { unreadable, .. } => {
            is_of_another_folder(&folder, &unreadable)?;
            None
        }
    };
    // Before anything is made.
    if let Some(why) = providers::missing(&provider, go.program.as_deref(), &folder) {
        return Err(refused(why));
    }
    not_by_accident(&folder)?;
    if let Some(before) = &before
        && !background::ended(&before.directory)
    {
        if background::running(&before.directory) {
            return Err(must_stop(before));
        }
        return Err(refused(
            "the host of this folder's session is still ending. Try again in a moment",
        ));
    }
    // Before it becomes an older one.
    if let Some(before) = &before {
        for words in left_behind(before) {
            eprintln!("zrig: {words}.");
        }
    }
    let program = go.program.clone();
    let session = sessions.make_another(
        &folder,
        &provider,
        program,
        before.as_ref(),
        background::taken,
    )?;
    if let Some(before) = before {
        eprintln!(
            "zrig: this is session {} of {}. Session {} stays as it is. `zrig list` shows it, but \
             no command opens it again yet.",
            session.about.number,
            name(&folder),
            before.about.number
        );
    }
    open(session, go, plain)
}

/// What a person may still expect of a session that is about to become an older one.
fn left_behind(session: &Session) -> Vec<String> {
    let number = session.about.number;
    let state = match background::look(&session.directory) {
        Ok(state) => state.unwrap_or_default(),
        Err(why) => {
            return vec![format!(
                "it is not known whether a request in session {number} was left without an \
                 answer, because the session cannot be read: {why}"
            )];
        }
    };
    let mut words = Vec::new();
    match unanswered(&state) {
        0 => {}
        1 => words.push(format!(
            "in session {number}, a request got no answer before its provider ended"
        )),
        many => words.push(format!(
            "in session {number}, {many} requests got no answer before their provider ended"
        )),
    }
    if state.actors.iter().any(|it| it.id.as_str() == "phone") {
        words.push(format!(
            "a phone that was set up for session {number} cannot enter the new one. To use it \
             there, start with --phone and set it up again"
        ));
    }
    words
}

/// How many requests the last run left open. A host that stopped has withdrawn them, and
/// one that was killed could not.
fn unanswered(state: &State) -> usize {
    let last = state.run.as_ref().map(|run| run.id);
    let of_the_last = |turn| {
        let turn = state.turns.iter().find(|it| Some(&it.id) == turn);
        turn.is_none_or(|it| Some(it.run) == last)
    };
    let open = state.requests.iter().filter(|it| match it.status {
        RequestStatus::Pending => true,
        RequestStatus::Withdrawn => it.reason == Some(WithdrawReason::RunEnded),
        RequestStatus::Decided => false,
    });
    open.filter(|it| of_the_last(it.turn.as_ref())).count()
}

/// Starts the session's host if there is none, and shows it.
fn open(session: Session, go: Go, plain: bool) -> io::Result<()> {
    let runs = background::running(&session.directory);
    if runs && go.phone && background::phone(&session.directory).is_none() {
        return Err(refused(
            "the host of this session runs, and no phone may connect to it. Use `zrig stop`, \
             and then `zrig --phone`",
        ));
    }
    let mut session = session;
    if let Some(program) = go.program
        && session.about.program.as_ref() != Some(&program)
    {
        if runs {
            return Err(must_stop(&session));
        }
        session = background::sessions()?.use_program(&session, program)?;
    }
    let about = &session.about;
    let missing = providers::missing(&about.provider, about.program.as_deref(), &about.folder);
    eprintln!("zrig: {}.", providers::rules(&session));
    background::start_session(&session.directory, go.phone)?;
    attach(&session.directory, plain)?;
    // Without it, the session can still be read. The view has said why nothing runs.
    if let Some(why) = missing.filter(|_| !runs) {
        eprintln!("zrig: {why}");
    }
    // To standard error, so that redirected output holds only the session.
    eprintln!(
        "zrig: the session goes on. Here, `zrig` returns to it and `zrig stop` ends its host."
    );
    Ok(())
}

fn keeps_its_provider(session: &Session, asked: Option<&str>) -> io::Result<()> {
    let its = provider_of(session);
    if asked.is_none_or(|asked| asked == its) {
        return Ok(());
    }
    Err(refused(format!(
        "this folder has a session with {its}, and it stays with that provider. `zrig` returns \
         to it, and `zrig new --provider {}` starts another one",
        asked.unwrap_or_default()
    )))
}

fn must_stop(session: &Session) -> io::Error {
    let folder = name(&session.about.folder);
    refused(format!(
        "the host of this session is running. End it first: `zrig stop` in {folder}"
    ))
}

/// What a person can do in a folder without a session.
fn nothing_here(folder: &Path, around: Option<&Session>, gone: &[Session]) -> String {
    let mut words = format!("{} has no session.\n", name(folder));
    for provider in providers::NAMES {
        words += &format!("  zrig --provider {provider}   starts one here\n");
    }
    words += "  zrig demo               shows a scripted one, without any AI";
    if let Some(around) = around {
        let folder = name(&around.about.folder);
        words += &format!("\nThere is a session in {folder}. Go there to return to it.");
    }
    if !gone.is_empty() {
        words += "\nThese sessions have a folder that is not there any more:";
        for session in gone {
            words += &format!("\n  {}", name(&session.about.folder));
        }
        words +=
            "\nIf this is one of them under a new name, `zrig move <old folder>` goes on with it.";
    }
    words
}

/// There must not be a second session for one folder, and only a person knows whose the
/// unreadable ones are. Once the folder has a session, nobody is asked again.
fn is_of_another_folder(folder: &Path, unreadable: &[String]) -> io::Result<()> {
    if unreadable.is_empty() {
        return Ok(());
    }
    let question = format!(
        "a session cannot be read, so it is not known whether it belongs to this folder.\n  \
         {}\nIs {} another folder, which needs a session of its own?",
        unreadable.join("\n  "),
        name(folder)
    );
    agreed(&question)
}

/// A provider can work on everything in its folder.
fn not_by_accident(folder: &Path) -> io::Result<()> {
    if !is_wide(folder, env::home_dir().as_deref())? {
        return Ok(());
    }
    let question = format!(
        "{} is not a single project. The provider could work on everything in it. Start here?",
        name(folder)
    );
    agreed(&question)
}

/// Only a person at a terminal can agree.
fn agreed(question: &str) -> io::Result<()> {
    let mut input = io::stdin().lock();
    if !input.is_terminal() || !io::stderr().is_terminal() {
        return Err(refused(format!(
            "{question} Only somebody at a terminal can say yes"
        )));
    }
    eprint!("zrig: {question} Type yes to do so: ");
    io::stderr().flush()?;
    let mut answer = String::new();
    input.read_line(&mut answer)?;
    if answer.trim() == "yes" {
        Ok(())
    } else {
        Err(refused("nothing was started or changed"))
    }
}

/// The session of `folder`, or of the one that the person is in.
fn chosen(folder: Option<&Path>) -> io::Result<Option<Session>> {
    let folder = match folder {
        Some(folder) => folder.to_owned(),
        None => env::current_dir()?,
    };
    background::sessions()?.named(&folder)
}

fn no_session(folder: Option<&Path>) -> io::Error {
    let folder = folder.map_or_else(|| "this folder".into(), name);
    refused(format!(
        "{folder} has no session. `zrig list` shows the ones that there are"
    ))
}

pub fn stop(folder: Option<&Path>) -> io::Result<()> {
    let session = chosen(folder)?.ok_or_else(|| no_session(folder))?;
    say_stopped(background::stop(&session.directory)?)
}

pub fn phone(folder: Option<&Path>) -> io::Result<()> {
    let session = chosen(folder)?.ok_or_else(|| no_session(folder))?;
    let Some(file) = background::phone(&session.directory) else {
        return Err(refused(if background::running(&session.directory) {
            "no phone may connect to this session. Use `zrig stop`, and then `zrig --phone`"
        } else {
            "no host is running; `zrig --phone` starts one that a phone can reach"
        }));
    };
    writeln!(io::stdout(), "{}", file.display())
}

pub fn list() -> io::Result<()> {
    let (sessions, unreadable) = background::sessions()?.all()?;
    let mut out = io::stdout().lock();
    if sessions.is_empty() && unreadable.is_empty() {
        return writeln!(out, "zrig: there are no sessions");
    }
    for (at, session) in sessions.iter().enumerate() {
        // They are in the order of the folders and numbers.
        let folder = &session.about.folder;
        let next = sessions.get(at + 1);
        let is_current = next.is_none_or(|next| next.about.folder != *folder);
        let state = if background::running(&session.directory) {
            "running"
        } else {
            "stopped"
        };
        let mut notes = vec![format!("session {}", session.about.number)];
        notes.extend(session.age());
        if !is_current {
            notes.push("an older one".into());
        }
        if !folder.is_dir() {
            notes.push("the folder is gone".into());
        }
        let (folder, notes) = (name(folder), notes.join(", "));
        writeln!(
            out,
            "{state}  {:8}  {folder}   ({notes})",
            provider_of(session)
        )?;
    }
    for it in unreadable {
        writeln!(out, "unreadable  {}", it.why)?;
    }
    Ok(())
}

/// Goes on in this folder with the session of one that is not there any more.
pub fn move_here(old: &Path) -> io::Result<()> {
    if old.exists() {
        return Err(refused(format!(
            "{} is still there, so its session stays there",
            name(old)
        )));
    }
    let session = chosen(Some(old))?.ok_or_else(|| no_session(Some(old)))?;
    if background::running(&session.directory) {
        return Err(refused(format!(
            "the host of this session still works with the old path. Use `zrig stop \"{}\"` first",
            old.display()
        )));
    }
    let folder: PathBuf = env::current_dir()?;
    let sessions = background::sessions()?;
    match sessions.find(&folder)? {
        Found::Nothing { unreadable, .. } => is_of_another_folder(&folder, &unreadable)?,
        Found::Unreadable(why) => return Err(refused(why)),
        Found::Session(_) | Found::Replaced(_) => {}
    }
    not_by_accident(&folder)?;
    sessions.move_all(&session.about.folder, &folder)?;
    let words = format!("the session goes on in {}. `zrig` opens it", name(&folder));
    writeln!(io::stdout(), "zrig: {words}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RIG-SES-001: after a stop they are withdrawn, and after a kill they are not.
    #[test]
    fn only_what_the_last_run_left_open_counts_as_unanswered() {
        let request = |turn: &str, status: &str, reason: Option<&str>| {
            let mut request = serde_json::json!({
                "id": format!("r-{turn}-{status}-{reason:?}").replace(['"', '(', ')'], ""),
                "revision": 1, "sequence": 1, "turn": turn, "digest": "",
                "ask": {"kind": "question", "questions": []}, "status": status,
            });
            if let Some(reason) = reason {
                request["reason"] = reason.into();
            }
            request
        };
        let count = |requests: &[serde_json::Value]| {
            let turn =
                |id: &str, run: u64| serde_json::json!({"id": id, "run": run, "interrupts": []});
            let state = serde_json::json!({
                "actors": [], "items": [], "unsupported": [], "requests": requests,
                "turns": [turn("old", 1), turn("last", 2)],
                "run": {"id": 2, "label": "x", "status": "ended", "capabilities": {}},
            });
            unanswered(&serde_json::from_value(state).unwrap())
        };
        assert_eq!(count(&[]), 0);
        let left = request("last", "withdrawn", Some("run_ended"));
        let killed = request("last", "pending", None);
        assert_eq!(count(&[left.clone(), killed]), 2);
        let settled = [
            request("last", "decided", None),
            request("last", "withdrawn", Some("interrupted")),
            request("last", "withdrawn", Some("provider")),
            request("old", "withdrawn", Some("run_ended")),
        ];
        assert_eq!(count(&settled), 0);
    }
}
