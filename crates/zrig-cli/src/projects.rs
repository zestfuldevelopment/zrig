//! The commands for the sessions of a person's folders.

use std::env;
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};

use crate::sessions::{Found, Mode, Session, is_wide, shown};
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

/// Goes to the session of this folder. Only `--provider` makes one.
pub fn go(go: Go, plain: bool) -> io::Result<()> {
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
    let folder = env::current_dir()?;
    if let Some(program) = go.program.as_deref()
        && let Some(why) = providers::missing("", Some(program), &folder)
    {
        return Err(refused(why));
    }
    let sessions = background::sessions()?;
    // First what has to be asked, and only then anything is written.
    let next = match (sessions.find(&folder)?, &go.provider) {
        (Found::Session(session), _) => {
            keeps_its_provider(&session, go.provider.as_deref())?;
            Next::Open(session)
        }
        (Found::Replaced(session), _) => {
            keeps_its_provider(&session, go.provider.as_deref())?;
            let question = format!(
                "{} is not the folder that this session was for: that one had the same name. \
                 Go on with the old session here?",
                name(&folder)
            );
            agreed(&question)?;
            not_by_accident(&folder)?;
            Next::Take(session)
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
            if let Some(why) = providers::missing(provider, go.program.as_deref(), &folder) {
                return Err(refused(why));
            }
            is_of_another_folder(&folder, &unreadable)?;
            not_by_accident(&folder)?;
            Next::Make(provider.clone())
        }
    };
    let runs = next.fits(&go)?;
    let (provider, mode) = match &next {
        Next::Open(session) | Next::Take(session) => (provider_of(session), session.about.mode),
        Next::Make(provider) => (provider.as_str(), Mode::Edits),
    };
    let (place, rules) = (name(&folder), providers::rules(provider, mode));
    eprintln!("zrig: the folder is {place}, and {rules}.");
    // Nobody has to read this again when they come back.
    if !runs && !go.yes {
        has_read()?;
    }
    // Another window may have started the host while this one waited.
    next.fits(&go)?;
    let mut session = match next {
        Next::Open(session) => session,
        Next::Take(session) => sessions.move_to(&session, &folder)?,
        Next::Make(provider) => {
            let session = sessions.make(&folder, &provider, go.program.clone())?;
            // Somebody else may have been faster.
            keeps_its_provider(&session, Some(&provider))?;
            Next::Open(session.clone()).fits(&go)?;
            session
        }
    };
    let runs = background::running(&session.directory);
    if let Some(program) = go.program
        && session.about.program.as_ref() != Some(&program)
    {
        session = sessions.use_program(&session, program)?;
    }
    let about = &session.about;
    let missing = providers::missing(&about.provider, about.program.as_deref(), &about.folder);
    background::start_session(&session.directory, go.phone)?;
    attach(&session.directory, plain, left)?;
    // Without it, the session can still be read. The view has said why nothing runs.
    if let Some(why) = missing.filter(|_| !runs) {
        eprintln!("zrig: {why}");
    }
    // To standard error, so that redirected output holds only the session.
    eprintln!("{}", left(&session.directory));
    Ok(())
}

fn left(directory: &Path) -> String {
    let words = if background::running(directory) {
        "zrig: the session goes on. Here, `zrig` returns to it and `zrig stop` ends its host."
    } else {
        "zrig: the host of this session has ended. Here, `zrig` starts it again."
    };
    words.into()
}

/// What `zrig` does once everything is asked.
enum Next {
    Open(Session),
    /// This folder has the path of the one that the session was for.
    Take(Session),
    /// With this provider.
    Make(String),
}

impl Next {
    /// Whether a host runs. It keeps the folder, the phone and the program that it was
    /// started with, so this fails if somebody asks for another.
    fn fits(&self, go: &Go) -> io::Result<bool> {
        let (Self::Open(session) | Self::Take(session)) = self else {
            return Ok(false);
        };
        if !background::running(&session.directory) {
            return Ok(false);
        }
        if go.phone && background::phone(&session.directory).is_none() {
            return Err(refused(
                "the host of this session runs, and no phone may connect to it. Use `zrig \
                 stop`, and then `zrig --phone`",
            ));
        }
        let other_program = go.program.is_some() && session.about.program != go.program;
        if other_program || matches!(self, Self::Take(_)) {
            return Err(must_stop(session));
        }
        Ok(true)
    }
}

fn keeps_its_provider(session: &Session, asked: Option<&str>) -> io::Result<()> {
    let its = provider_of(session);
    if asked.is_none_or(|asked| asked == its) {
        return Ok(());
    }
    Err(refused(format!(
        "this folder has a session with {its}, and it stays with that provider. `zrig` returns \
         to it"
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

/// Waits until somebody at a terminal has read what the provider may do. Until then
/// nothing of it runs, and nothing is written.
fn has_read() -> io::Result<()> {
    if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        return Err(refused(
            "a provider starts only after somebody has read this at a terminal and pressed \
             Enter. In a script, --yes replaces that",
        ));
    }
    eprint!("zrig: Press Enter to go on, or Ctrl-C to leave: ");
    io::stderr().flush()?;
    let mut answer = String::new();
    let read = io::stdin().lock().read_line(&mut answer)?;
    if read == 0 || !matches!(answer.trim(), "" | "yes") {
        return Err(refused("nothing was started or changed"));
    }
    Ok(())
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
    for session in &sessions {
        let state = if background::running(&session.directory) {
            "running"
        } else {
            "stopped"
        };
        let gone = if session.about.folder.is_dir() {
            ""
        } else {
            "   (the folder is gone)"
        };
        let folder = name(&session.about.folder);
        writeln!(out, "{state}  {:8}  {folder}{gone}", provider_of(session))?;
    }
    for why in unreadable {
        writeln!(out, "unreadable  {why}")?;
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
    if let Found::Nothing { unreadable, .. } = sessions.find(&folder)? {
        is_of_another_folder(&folder, &unreadable)?;
    }
    not_by_accident(&folder)?;
    sessions.move_to(&session, &folder)?;
    let words = format!("the session goes on in {}. `zrig` opens it", name(&folder));
    writeln!(io::stdout(), "zrig: {words}")
}
