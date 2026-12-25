//! The commands for the sessions of a person's folders.

use std::collections::BTreeMap;
use std::env;
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use zrig_core::proto::{ActorId, SCHEMA, Snapshot, State};
use zrig_host::host::{HostError, Stored};
use zrig_host::listen::{LOCAL_DEVICE, is_inside};
use zrig_host::program::Exactly;
use zrig_store::StoreError;
use zrig_terminal::{Here, Read};

use crate::background::{NoPhone, Offer, Started, Yes};
use crate::sessions::{
    About, Found, Mode, Named, OfFolder, Place, Session, Sessions, harmless, has_changed, is_among,
    is_wide, shown,
};
use crate::{Go, attach, background, providers, width};

fn refused(words: impl Into<String>) -> io::Error {
    io::Error::other(words.into())
}

fn name(folder: &Path) -> String {
    shown(folder, env::home_dir().as_deref())
}

/// A sentence for a person, on standard error. At a terminal it breaks between words, so
/// that none is cut at the edge.
pub(crate) fn tell(line: &str) {
    let size = io::stderr()
        .is_terminal()
        .then(|| crossterm::terminal::size().ok());
    // Narrower than this, breaking it helps nobody. Much wider is hard to read.
    let Some(Some((columns @ 20.., _))) = size else {
        return eprintln!("{line}");
    };
    for row in zrig_terminal::hanging(line, usize::from(columns.min(80)), "zrig: ".len()) {
        eprintln!("{row}");
    }
}

/// How a person starts this session's provider.
fn provider_of(session: &Session) -> &str {
    &session.about.provider
}

/// The folder that this process is in. Refuses a provider or a program that cannot be meant.
fn checked(go: &Go) -> io::Result<PathBuf> {
    let choices = providers::NAMES.join(", ");
    if let Some(provider) = &go.provider
        && !providers::NAMES.contains(&provider.as_str())
    {
        return Err(refused(format!(
            "there is no provider \"{provider}\". There is: {choices}"
        )));
    }
    // Never another one in its place: somebody may have named it because of what it allows.
    if let Some(mode) = &go.mode
        && Mode::named(mode).is_none()
    {
        let choices = Mode::NAMES.map(|(name, _)| name).join(", ");
        return Err(refused(format!(
            "this zrig has no mode \"{mode}\". There is: {choices}"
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
    Ok(folder)
}

/// Goes to the current session of this folder. Only `--provider` makes one, and only if
/// there is none.
pub fn go(go: Go, plain: bool) -> io::Result<()> {
    let folder = checked(&go)?;
    let sessions = background::sessions()?;
    let mut seen = Seen::Nothing;
    // First what has to be asked, and only then anything is written.
    let next = match (sessions.find(&folder)?, &go.provider) {
        (Found::Unreadable(why), _) => {
            no_unreadable_host(&folder, &sessions)?;
            return Err(refused(why));
        }
        (Found::Session(session), _) => {
            keeps_its_provider(&session, go.provider.as_deref())?;
            let joins = background::goes_on(&session.directory)?;
            is_the_newest(joins, &folder, &sessions)?;
            // Everything else asks for a start. A session that can only be read has none.
            let only_opens = !go.yes && !go.phone && go.provider.is_none() && go.program.is_none();
            if only_opens && !is_among(&folder, &sessions) {
                seen = match read(&session, plain)? {
                    Some(seen) => seen,
                    None => return Ok(()),
                };
            }
            Next::Open(session)
        }
        (Found::Replaced(session), _) => {
            keeps_its_provider(&session, go.provider.as_deref())?;
            not_among_our_files(&folder, &sessions)?;
            is_the_newest(false, &folder, &sessions)?;
            let host = if background::running(&session.directory)? {
                " Its host still runs in the old one and is ended then."
            } else {
                ""
            };
            agreed(&format!(
                "{} Go on with the old session here?{host}",
                is_another(&session)
            ))?;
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
        (Found::Nothing { .. }, Some(provider)) => {
            not_among_our_files(&folder, &sessions)?;
            if let Some(why) = providers::missing(provider, go.program.as_deref(), &folder) {
                return Err(refused(why));
            }
            is_of_another_folder(&folder, &sessions)?;
            not_by_accident(&folder)?;
            Next::Make(provider.clone())
        }
    };
    open(next, go, &folder, plain, seen)
}

/// What somebody has seen of a stopped session before they are asked to start it.
const MAY_BE_LEFT: &str = "zrig: Something that an earlier run had started may still be running.";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Seen {
    Nothing,
    All,
}

/// Shows a session without a host as it was stored. Nothing is started, asked or written.
/// `None` if that was all that somebody wanted.
fn read(session: &Session, plain: bool) -> io::Result<Option<Seen>> {
    if background::running(&session.directory)? {
        return Ok(Some(Seen::Nothing));
    }
    let stored = match background::look(&session.directory) {
        Ok(Some(stored)) if has_something(&stored.state) => stored,
        // The last: a host has just been started, and is joined.
        Ok(_) | Err(HostError::Store(StoreError::InUse(_))) => return Ok(Some(Seen::Nothing)),
        Err(error) => {
            let why = match error {
                HostError::Unreadable(why) => why,
                other => other.to_string(),
            };
            tell(&format!(
                "zrig: this session can't be shown as it was stored: {why}."
            ));
            return Ok(Some(Seen::Nothing));
        }
    };
    if show(stored, &session.about.folder, plain)? {
        return Ok(Some(Seen::All));
    }
    // The start, which would say it, does not come (RIG-LIFE-001, RIG-AUTH-003).
    if background::may_be_left(&session.directory) {
        tell(MAY_BE_LEFT);
    }
    tell("zrig: nothing was started. Here, `zrig` shows this session again.");
    Ok(None)
}

/// Whether there is anything to read, and not just a run that never came to a turn.
fn has_something(state: &State) -> bool {
    !(state.items.is_empty() && state.requests.is_empty() && state.turns.is_empty())
}

/// True if somebody may want to start it again.
fn show(stored: Stored, folder: &Path, plain: bool) -> io::Result<bool> {
    let stored = Snapshot {
        schema: SCHEMA,
        session: stored.session,
        attach: 0,
        cursor: stored.cursor,
        event: stored.event,
        state: stored.state,
    };
    let me = ActorId::new(LOCAL_DEVICE).expect("the name is valid");
    let here = Here {
        folder: Some(folder.to_owned()),
        ..Here::default()
    };
    if !plain && zrig_terminal::can_be_interactive() {
        return Ok(zrig_terminal::read_stopped(stored, me, here)? == Read::StartAgain);
    }
    let mut out = io::stdout().lock();
    let width = width(out.is_terminal(), crossterm::terminal::size);
    zrig_terminal::print_stopped(stored, me, here, &mut out, width)?;
    // Whoever writes it to a file wants this session there once.
    Ok(somebody_is_there() && out.is_terminal())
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
    let folder = checked(&go)?;
    let sessions = background::sessions()?;
    not_among_our_files(&folder, &sessions)?;
    // Before anything is asked.
    no_unreadable_host(&folder, &sessions)?;
    let found = sessions.find(&folder)?;
    let is_another_folder = matches!(found, Found::Replaced(_));
    let before = match found {
        Found::Unreadable(why) => return Err(refused(why)),
        Found::Nothing { .. } => return self::go(go, plain),
        Found::Session(before) | Found::Replaced(before) => before,
    };
    let has_no_host = |before: &Session| match background::goes_on(&before.directory)? {
        true if is_another_folder => Err(refused(format!(
            "the host of the session that was here still runs in the old folder. End it first: \
             `{}`",
            stop_anyway(None)
        ))),
        true => Err(must_stop(before)),
        false => Ok(()),
    };
    has_no_host(&before)?;
    let mode = mode_of_a_new_one(&go, &provider, &folder)?;
    if let Some(why) = providers::missing(&provider, go.program.as_deref(), &folder) {
        return Err(refused(why));
    }
    if is_another_folder {
        agreed(&format!(
            "{} Start a new session here? The old one stays as it is, but `zrig move` can't \
             bring it to its own folder any more.",
            is_another(&before)
        ))?;
        not_by_accident(&folder)?;
    }
    is_of_another_folder(&folder, &sessions)?;
    background::let_it_end(&before.directory)?;
    // A faster window may have started another one.
    has_no_host(&before)?;
    for words in left_behind(&before) {
        tell(&format!("zrig: {words}."));
    }
    let number = before.about.number;
    let next = sessions.next(&before, &folder, &provider, mode)?;
    tell(&format!(
        "zrig: this will be session {} of {}. Session {number} stays as it is. `zrig list` shows \
         it, but no command opens it again yet.",
        next.number,
        name(&folder)
    ));
    open(
        Next::Another(before, next),
        go,
        &folder,
        plain,
        Seen::Nothing,
    )
}

/// What a person may still expect of a session that is about to become an older one.
fn left_behind(session: &Session) -> Vec<String> {
    let number = session.about.number;
    let mut words: Vec<String> = still_running(session).into_iter().collect();
    let state = match background::look(&session.directory) {
        Ok(stored) => stored.map(|it| it.state).unwrap_or_default(),
        Err(why) => {
            words.push(format!(
                "it is not known whether a request in session {number} was left without an \
                 answer, because the session cannot be read: {why}"
            ));
            return words;
        }
    };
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

/// Whether something that the provider of this session had started may still be running. A
/// new session would never say it (RIG-LIFE-001, RIG-AUTH-003).
fn still_running(session: &Session) -> Option<String> {
    let number = session.about.number;
    match background::left_behind(&session.directory) {
        Ok(Some(said)) => Some(format!(
            "in session {number}: {}",
            harmless(&said).trim_end_matches('.')
        )),
        Ok(None) => background::may_be_left(&session.directory)
            .then(|| format!("something that session {number} had started may still be running")),
        Err(why) => Some(format!(
            "it is not known whether something that session {number} had started is still \
             running: {why}"
        )),
    }
}

/// How many requests the last run left without an answer.
fn unanswered(state: &State) -> usize {
    let open = state.requests.iter();
    open.filter(|it| zrig_terminal::was_unanswered(state, it))
        .count()
}

/// Asks what has to be asked, starts the session's host if there is none, and shows it.
fn open(next: Next, go: Go, folder: &Path, plain: bool, seen: Seen) -> io::Result<()> {
    let sessions = background::sessions()?;
    // An earlier zrig made one here. It can be read, and nothing of the provider starts.
    let only_read = is_among(folder, &sessions);
    if let Next::Open(session) = &next
        && only_read
    {
        let place = name(folder);
        let words = among_our_files(folder);
        let way_out = format!(
            "`zrig move \"{}\"` there takes this session along",
            folder.display()
        );
        // Only then the host is sure to start nothing.
        if !is_inside(&session.directory, folder) {
            return Err(refused(format!("{words}. {way_out}")));
        }
        tell(&format!(
            "zrig: {words}. {way_out}. The session of {place} can still be read."
        ));
    }
    // Before anything else: a stop from now on means this start too, until somebody agrees.
    let stops = || next.stops(&sessions, folder);
    let since = stops()?;
    let runs = next.fits(&go)?;
    let reads_unsaid = match &next {
        Next::Make(provider) => reads_unsaid(&go, provider, folder),
        Next::Another(_, about) => reads_unsaid(&go, &about.provider, folder),
        _ => false,
    };
    let mut about = match &next {
        Next::Open(session) => session.about.clone(),
        Next::Take(session) => session.about.moved_to(folder)?,
        Next::Make(provider) => {
            sessions.first(folder, provider, mode_of_a_new_one(&go, provider, folder)?)?
        }
        Next::Another(_, about) => about.clone(),
    };
    about.program = go.program.clone().or(about.program);
    let ended = match &next {
        Next::Open(session) if runs => background::ended(&session.directory)?,
        _ => None,
    };
    if let Some(ended) = ended.as_ref().filter(|_| !only_read) {
        // On macOS with System Integrity Protection on, the host can't see all that a
        // provider starts, so it can't say that nothing is left (RIG-LIFE-001, RIG-AUTH-003).
        let left = if cfg!(target_os = "macos") || ended.left() {
            " Something that it had started may still be running."
        } else {
            ""
        };
        tell(&format!(
            "zrig: {} {}. The host goes on without it.{left} A new start doesn't know this \
             conversation.",
            providers::name(&about.provider),
            ended.how()
        ));
        if let Some(said) = ended.said() {
            tell(&format!(
                "zrig: The session's last note on it: {}",
                harmless(said)
            ));
        }
    }
    // No host goes on that could tell about the run before this one.
    if let Next::Open(session) | Next::Take(session) = &next
        && !runs
        && !only_read
        && background::may_be_left(&session.directory)
    {
        tell(MAY_BE_LEFT);
    }
    let is_anothers = match (&next, &ended) {
        (_, Some(ended)) => ended.is_of_another_zrig,
        (Next::Open(session), None) if runs => background::is_of_another_zrig(&session.directory)?,
        _ => false,
    };
    // Without a terminal and without --yes, a session whose provider has ended is only shown.
    let is_start = !runs || ended.is_some() && !is_anothers && (go.yes || somebody_is_there());
    if is_start && !only_read {
        let own = match &next {
            Next::Open(session) | Next::Take(session) => Some(session),
            Next::Make(_) | Next::Another(..) => None,
        };
        no_other_host(own, folder, &sessions)?;
    }
    let change = match &next {
        // A host that goes on keeps its mode.
        Next::Open(session) | Next::Take(session) if !runs && !only_read => {
            other_mode(session, &go, folder)?
        }
        _ => None,
    };
    about.mode = change.unwrap_or(about.mode);
    if is_start && !only_read {
        can_be_kept(about.mode, &about.provider, folder)?;
    }
    let rules = Rules::of(&about, folder);
    if is_anothers && !only_read {
        tell(&format!("zrig: the folder is {}.", rules.place));
        let words = is_from_another_zrig(&about.provider);
        // Nobody can agree to rules that this zrig does not know.
        if ended.is_some() && go.yes {
            return Err(refused(format!("nothing was started. {words}")));
        }
        tell(&format!("zrig: {words}."));
    } else if !only_read {
        rules.say(is_start && !go.yes);
    }
    if reads_unsaid {
        tell(&format!(
            "zrig: --yes alone doesn't let {} read by itself. A new session needs --mode \
             reads_and_edits too, this one a yes at a terminal.",
            rules.provider
        ));
    }
    // The host knows best where it finds the program, but that one can be gone by now.
    let found = |about: &About| {
        providers::program(&about.provider, about.program.as_deref(), &about.folder)
    };
    let its = ended.as_ref().and_then(background::Ended::program);
    let its = its.filter(|program| program.is_file());
    let program = its.map(Path::to_owned).or_else(|| found(&about));
    let mut offer = Offer {
        about,
        phone: go.phone,
        since,
        program: Exactly::of(program.as_deref()),
        after: ended.clone(),
    };
    // A host that goes on lets in whom it was started for.
    let lets_in = match (&next, &ended) {
        (Next::Open(session), Some(_)) if !is_anothers => {
            background::phone(&session.directory)?.is_ok()
        }
        _ => false,
    };
    if go.phone || lets_in {
        tell(
            "zrig: With --phone, a phone on this computer can connect, send messages and answer \
             requests until the host stops. Commands that run on this computer, also those of \
             the provider, could read its key and do the same.",
        );
    }
    // Nobody has to read this again when they come back to a provider that runs.
    let mut yes = go.yes.then(|| Yes(offer.clone()));
    if only_read {
        // No provider starts, so there is nothing to agree to.
        yes = (!runs).then(|| Yes(offer.clone()));
    } else if is_start && yes.is_none() {
        yes = Some(has_read(offer.clone(), stops, seen)?);
    }
    // Another window may have started the host while this one waited. If it has changed the
    // session, the host that is started or joined below serves something else.
    next.fits(&go)?;
    let mut session = match next {
        Next::Open(session) => session,
        Next::Take(session) => {
            // Not the host of a window that has taken the session in the meantime.
            let since = yes.as_ref().map_or(offer.since, |Yes(offer)| offer.since);
            let make_way = || {
                background::make_way(&session.directory, since, || Sessions::unchanged(&session))
            };
            make_way()?;
            match sessions.move_to(&session, folder) {
                // That of a window which still waited to start one has just begun.
                Err(error) if error.kind() == io::ErrorKind::ResourceBusy => {
                    make_way()?;
                    sessions.move_to(&session, folder)?
                }
                moved => moved?,
            }
        }
        Next::Make(provider) => {
            let session = sessions.make(&offer.about)?;
            // Somebody else may have been faster.
            keeps_its_provider(&session, Some(&provider))?;
            let runs = Next::Open(session.clone()).fits(&go)?;
            if !runs && session.about.digest() != offer.about.digest() {
                return Err(has_changed(folder));
            }
            session
        }
        Next::Another(before, _) => {
            let since = yes.as_ref().map_or(offer.since, |Yes(offer)| offer.since);
            let session = sessions.make_another(&offer.about, &before, since)?;
            // From now on a stop means the new one, which nobody has stopped yet.
            offer.since = 0;
            if let Some(Yes(offer)) = &mut yes {
                offer.since = 0;
            }
            session
        }
    };
    let mut runs = background::goes_on(&session.directory)?;
    if let Some(program) = go.program
        && session.about.program.as_ref() != Some(&program)
    {
        // It keeps the old one until it has ended.
        background::let_it_end(&session.directory)?;
        session = sessions.use_program(&session, program)?;
    }
    if let Some(mode) = change {
        if session.about.mode != mode {
            background::let_it_end(&session.directory)?;
            session = sessions.use_mode(&session, mode)?;
        }
        // If this can't be noted, somebody is asked once more.
        let _ = session.keep_its_mode();
    }
    let about = &session.about;
    let missing = providers::missing(&about.provider, about.program.as_deref(), &about.folder);
    if ended.is_some() && yes.is_some() {
        runs = false;
    }
    let started = loop {
        let started = match &yes {
            // Only here is a host started or a run asked for.
            Some(yes) if !runs => {
                // Again: a host can have ended since, or somebody was asked in between. One
                // of a session that can be read serves only the current one, so one that is
                // about to give up does not count here.
                if !only_read {
                    no_unreadable_host(folder, &sessions)?;
                }
                background::start_session(&session.directory, yes)?
            }
            // The yes has the count of stops from when it was given. Those before it do not
            // concern this start.
            _ => {
                let agreed = yes.as_ref().map_or(&offer, |Yes(offer)| offer);
                background::join_session(&session.directory, agreed)?
            }
        };
        if started != Started::NeedsYes {
            break started;
        }
        tell("zrig: the host that ran here has ended in the meantime.");
        // This zrig starts the next one, by its own rules.
        if is_anothers && !only_read {
            rules.say(!go.yes);
        }
        // The last yes was for another start than the one that follows now.
        let last = yes.as_ref().map_or(&offer, |Yes(offer)| offer);
        let offer = Offer {
            program: Exactly::of(found(&last.about).as_deref()),
            after: None,
            ..last.clone()
        };
        yes = Some(if go.yes || only_read {
            Yes(offer)
        } else {
            has_read(
                offer,
                || background::stops(&session.directory),
                Seen::Nothing,
            )?
        });
        runs = false;
    };
    if started == Started::Another {
        return Err(has_changed(folder));
    }
    // Another window was faster, and it had another zrig.
    if !is_anothers && !only_read && background::is_of_another_zrig(&session.directory)? {
        tell(&format!(
            "zrig: {}.",
            is_from_another_zrig(&session.about.provider)
        ));
    }
    let here = Here {
        // Among zrig's files, it would only be refused again.
        start_over: (!only_read).then(|| ("zrig stop".into(), "zrig".into())),
        folder: Some(session.about.folder.clone()),
    };
    let after = move |directory: &Path| left(directory, only_read);
    attach(&session.directory, plain, here, after)?;
    // Without it, the session can still be read. The view has said why nothing runs.
    if let Some(why) = missing.filter(|_| !runs) {
        tell(&format!("zrig: {why}"));
    }
    // To standard error, so that redirected output holds only the session.
    tell(&left(&session.directory, only_read));
    Ok(())
}

fn left(directory: &Path, only_read: bool) -> String {
    background::left(
        directory,
        "zrig: the session goes on. Here, `zrig` returns to it and `zrig stop` ends its host.",
        || stopped(directory, only_read),
    )
}

/// What `zrig` does next in the folder of a session whose host has ended: it shows a session
/// that has something to read, and starts one that has nothing. Where no provider may work,
/// it only shows it. A host that was asked to stop may still hold the session, and then
/// nothing is said of what comes next.
fn stopped(session: &Path, only_read: bool) -> &'static str {
    if only_read {
        return "zrig: this session has stopped. Here, `zrig` shows it.";
    }
    match background::look(session) {
        Ok(Some(stored)) if has_something(&stored.state) => {
            "zrig: this session has stopped. Here, `zrig` shows it, and can start it again."
        }
        Ok(_) => "zrig: this session has stopped. Here, `zrig` starts it again.",
        Err(_) => "zrig: this session has stopped.",
    }
}

/// What `zrig` does once everything is asked.
enum Next {
    Open(Session),
    /// This folder has the path of the one that the session was for.
    Take(Session),
    /// With this provider.
    Make(String),
    /// After this one, the one that is agreed to.
    Another(Session, About),
}

impl Next {
    /// How often somebody has said stop to this session. Another window can have made the
    /// folder's session by now.
    fn stops(&self, sessions: &Sessions, folder: &Path) -> io::Result<u64> {
        match self {
            Self::Open(session) | Self::Take(session) | Self::Another(session, _) => {
                background::stops(&session.directory)
            }
            Self::Make(_) => match sessions.find(folder)? {
                Found::Session(session) => background::stops(&session.directory),
                _ => Ok(0),
            },
        }
    }

    /// Whether a host runs here already. It keeps the phone and the program that it was
    /// started with, so this fails if somebody asks for another.
    fn fits(&self, go: &Go) -> io::Result<bool> {
        let Self::Open(session) = self else {
            return Ok(false);
        };
        // One that is asked to stop does not count: a new one has to follow it.
        if !background::goes_on(&session.directory)? {
            return Ok(false);
        }
        // Another window may have changed it before it started the host. What to do about
        // that host is nothing for this folder if it works in another one.
        let now = Sessions::at(&session.directory)?;
        if !now.about.is_for_the_folder_of(&session.about) {
            return Err(has_changed(&session.about.folder));
        }
        if go.phone && background::phone(&session.directory)? == Err(NoPhone::NotAllowed) {
            return Err(refused(
                "the host of this session runs, and no phone may connect to it. Use `zrig \
                 stop`, and then `zrig --phone`",
            ));
        }
        let another = go.mode().is_some_and(|mode| mode != now.about.mode);
        if another || go.program.is_some() && now.about.program != go.program {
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
         to it, and `zrig new --provider {}` starts another one",
        asked.unwrap_or_default()
    )))
}

/// What a person reads before a provider starts, by the rules of this zrig.
struct Rules {
    place: String,
    provider: String,
    rows: Vec<String>,
}

impl Rules {
    fn of(about: &About, folder: &Path) -> Self {
        let mut rows = providers::rules(&about.provider, about.mode);
        let program = about.program.as_ref();
        rows.extend(program.map(|program| format!("  Program: {}", name(program))));
        Self {
            place: name(folder),
            provider: providers::name(&about.provider).to_owned(),
            rows,
        }
    }

    fn say(&self, is_question: bool) {
        let Self {
            place, provider, ..
        } = self;
        if is_question {
            tell(&format!("zrig: start {provider} in {place}?"));
        } else {
            tell(&format!("zrig: the folder is {place}."));
        }
        for row in &self.rows {
            // A long path stays one line, so that it can be copied.
            match row.starts_with("  Program: ") {
                true => eprintln!("{row}"),
                false => tell(row),
            }
        }
    }
}

/// Such as one from before an update. It would start the provider by its own rules.
fn is_from_another_zrig(provider: &str) -> String {
    let provider = providers::name(provider);
    format!(
        "the host of this session is from another version of zrig, and this one can't tell by \
         which rules {provider} works there. `zrig stop`, then `zrig`, starts {provider} by the \
         rules of this one"
    )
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
        words +=
            "\nThe folders of these sessions are not there any more, or another one has the path:";
        for session in gone {
            words += &format!("\n  {}", name(&session.about.folder));
        }
        words +=
            "\nIf this is one of them under a new name, `zrig move <old folder>` goes on with it.";
    }
    words
}

/// A session that can't be read and names no folder could be a newer one of `folder`. Then
/// the one that was found is an older one, so that is said before zrig goes on with it.
/// Whoever `joins` a host that runs already starts nothing.
fn is_the_newest(joins: bool, folder: &Path, sessions: &Sessions) -> io::Result<()> {
    if !joins {
        no_unreadable_host(folder, sessions)?;
    }
    for it in sessions.of_no_known_folder()? {
        eprintln!(
            "zrig: a session can't be read. It could be a newer one of this folder. {}",
            it.why
        );
    }
    Ok(())
}

/// If a host runs for a session that can't be read and may be of `folder`, no provider
/// starts there, whatever anybody answers: it could be the second one.
fn no_unreadable_host(folder: &Path, sessions: &Sessions) -> io::Result<()> {
    for it in sessions.of_folder(folder)?.unreadable {
        if !background::running(&it.directory)? {
            continue;
        }
        let (which, stop) = if it.is_not_of(folder) {
            ("the folder that had this name", stop_anyway(None))
        } else {
            ("this folder", "zrig stop".into())
        };
        return Err(refused(format!(
            "a host still runs for {which}, for a session that can't be read. {}\nEnd it first: \
             `{stop}`",
            it.why
        )));
    }
    for it in sessions.of_no_known_folder()? {
        if background::running(&it.directory)? {
            return Err(refused(format!(
                "a host runs for a session whose file can't be read, so zrig can't tell which \
                 folder it belongs to. It could be {}. {}\nEnd that host first: `zrig stop \"{}\"`, \
                 which asks for a yes",
                name(folder),
                it.why,
                it.directory.display()
            )));
        }
    }
    Ok(())
}

/// Two providers must never work in one folder. The current session's own host ends by itself
/// if another one is chosen, but not if a file could not be read for a while, or if the folder
/// has been renamed since.
fn no_other_host(own: Option<&Session>, folder: &Path, sessions: &Sessions) -> io::Result<()> {
    for it in sessions.of_folder(folder)?.sessions {
        if own.is_some_and(|own| own.directory == it.directory)
            || !background::running(&it.directory)?
        {
            continue;
        }
        let (which, stop) = if it.is_not_of(folder) {
            ("the folder that had this name", stop_anyway(None))
        } else {
            ("this folder", "zrig stop".into())
        };
        return Err(refused(format!(
            "a host still runs for {which}, that of session {} of {}. End it first: `{stop}`",
            it.about.number,
            name(&it.about.folder)
        )));
    }
    no_unreadable_host(folder, sessions)
}

/// There must not be a second session for one folder, and only a person knows whose the
/// unreadable ones are. Once the folder has a session, nobody is asked again.
fn is_of_another_folder(folder: &Path, sessions: &Sessions) -> io::Result<()> {
    no_unreadable_host(folder, sessions)?;
    let unreadable = sessions.of_no_known_folder()?;
    if unreadable.is_empty() {
        return Ok(());
    }
    let why: Vec<&str> = unreadable.iter().map(|it| it.why.as_str()).collect();
    agreed(&format!(
        "a session cannot be read, so it is not known whether it belongs to this folder.\n  \
         {}\nIs {} another folder, which needs a session of its own?",
        why.join("\n  "),
        name(folder)
    ))
}

/// If zrig's own files are in the folder, a command of a provider could pass for the person
/// (RIG-AUTH-003). A yes would not help, so nobody is asked anything.
fn not_among_our_files(folder: &Path, sessions: &Sessions) -> io::Result<()> {
    if is_among(folder, sessions) {
        return Err(refused(among_our_files(folder)));
    }
    Ok(())
}

fn among_our_files(folder: &Path) -> String {
    format!(
        "zrig keeps its own files in {}, so no provider can work there: its commands could \
         write to them and pass for you. Start zrig in the folder of a project",
        name(folder)
    )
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

/// How long nothing may be typed before a question that follows a view.
const QUIET: Duration = Duration::from_millis(500);

/// Whether a question can be read and answered.
fn somebody_is_there() -> bool {
    io::stdin().is_terminal() && io::stderr().is_terminal()
}

/// Waits until somebody at a terminal has read what the provider may do. Until then
/// nothing of it runs, and nothing is written.
///
/// `stops` counts the stops. Any after the answer means the start as well.
fn has_read(
    mut offer: Offer,
    stops: impl FnOnce() -> io::Result<u64>,
    seen: Seen,
) -> io::Result<Yes> {
    if !somebody_is_there() {
        return Err(refused(
            "a provider starts only after somebody has read this at a terminal and pressed \
             Enter. In a script, --yes replaces that",
        ));
    }
    let mut to = "go on".to_owned();
    if seen == Seen::All {
        tell("zrig: A new start doesn't know this conversation.");
        to = format!("start {} again", providers::name(&offer.about.provider));
        // The Enter that has led here may have been pressed twice.
        if !zrig_terminal::forget_typed(QUIET)? {
            return Err(refused("nothing was started or changed"));
        }
    }
    eprint!("zrig: Press Enter to {to}, or Ctrl-C to leave: ");
    io::stderr().flush()?;
    let mut answer = String::new();
    let read = io::stdin().lock().read_line(&mut answer)?;
    if read == 0 || !matches!(answer.trim(), "" | "yes") {
        return Err(refused("nothing was started or changed"));
    }
    offer.since = stops()?;
    Ok(Yes(offer))
}

/// What the provider may do in a session that is made now.
fn mode_of_a_new_one(go: &Go, provider: &str, folder: &Path) -> io::Result<Mode> {
    let mode = match go.mode() {
        Some(named) => named,
        None if reads_unsaid(go, provider, folder) => Mode::Edits,
        None => providers::new_mode(provider, folder),
    };
    can_be_kept(mode, provider, folder)?;
    Ok(mode)
}

/// In a script nobody reads that the provider will read by itself, so `--yes` alone does not
/// allow it (RIG-AUTH-003).
fn reads_unsaid(go: &Go, provider: &str, folder: &Path) -> bool {
    let new = providers::new_mode(provider, folder);
    go.yes && go.mode().is_none() && new == Mode::ReadsAndEdits
}

/// Fails for a mode whose promises can't be kept with this provider on this system, or in
/// this folder.
fn can_be_kept(mode: Mode, provider: &str, folder: &Path) -> io::Result<()> {
    if mode == Mode::Edits || providers::can_read(provider, folder) {
        return Ok(());
    }
    let provider = providers::name(provider);
    let why = if providers::holds_keys(folder) {
        format!(
            "{} is one of the places for keys that zrig keeps {provider} out of when it reads \
             by itself",
            name(folder)
        )
    } else {
        format!("how {provider} reads by itself has not been checked on this system")
    };
    Err(refused(format!("{why}. `--mode edits` can be used")))
}

/// The mode that somebody has decided on for a session that there is already, or `None` if
/// nobody has. Nothing is written here: it counts only together with the yes to the start.
///
/// The provider reads by itself only after a yes to exactly that at a terminal, and `--yes`
/// is none (RIG-AUTH-003). Whoever has said no is not asked again, but can name the mode.
/// The way back only makes the provider ask more, so it needs no question.
fn other_mode(session: &Session, go: &Go, folder: &Path) -> io::Result<Option<Mode>> {
    let About { mode, provider, .. } = &session.about;
    let new = match go.mode() {
        Some(named) if named == *mode => return Ok(None),
        Some(Mode::Edits) => return Ok(Some(Mode::Edits)),
        Some(named) => {
            can_be_kept(named, provider, folder)?;
            if !somebody_is_there() {
                return Err(refused(
                    "this session has another mode, and only somebody at a terminal can let \
                     the provider read by itself in it",
                ));
            }
            named
        }
        None => {
            let new = providers::new_mode(provider, folder);
            let decided = *mode != Mode::Edits || new == *mode || session.keeps_its_mode();
            if decided || go.yes || !somebody_is_there() {
                return Ok(None);
            }
            new
        }
    };
    for row in providers::what_changes(provider) {
        tell(&row);
    }
    eprint!("zrig: Go on in the new way? Type yes to do so. Enter keeps the old way: ");
    io::stderr().flush()?;
    let mut answer = String::new();
    if io::stdin().lock().read_line(&mut answer)? == 0 {
        return Err(refused("nothing was started or changed"));
    }
    Ok(Some(if answer.trim() == "yes" { new } else { *mode }))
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

/// The folder that a person names, or the one that they are in.
fn chosen(folder: Option<&Path>) -> io::Result<PathBuf> {
    folder.map_or_else(env::current_dir, |folder| Ok(folder.to_owned()))
}

/// The session for that very folder, and not for another one that had its path.
fn its_session(folder: Option<&Path>, otherwise: &str) -> io::Result<Session> {
    match background::sessions()?.named(&chosen(folder)?)? {
        Some(Named::Its(session)) => Ok(session),
        Some(Named::Another(session)) => Err(is_not_its(&session, otherwise)),
        None => Err(no_session(folder)),
    }
}

fn is_not_its(session: &Session, otherwise: &str) -> io::Error {
    refused(format!(
        "{} If that one has another name now, go there. {otherwise}",
        is_another(session)
    ))
}

fn is_another(session: &Session) -> String {
    format!(
        "{} is not the folder that this session was for: that one had the same name.",
        name(&session.about.folder)
    )
}

fn no_session(folder: Option<&Path>) -> io::Error {
    let folder = folder.map_or_else(|| "this folder".into(), name);
    refused(format!(
        "{folder} has no session. `zrig list` shows the ones that there are"
    ))
}

/// With `yes` also the host of a folder that another one has replaced. That is the only
/// way to end it once its own folder is gone for good.
///
/// A session that can't be read is no reason to leave a host running, whether it is that
/// host's or another one of the folder. It is named afterwards.
pub fn stop(folder: Option<&Path>, yes: bool) -> io::Result<()> {
    let sessions = background::sessions()?;
    let whole = chosen(folder)?;
    if sessions.keeps(&whole) {
        return stop_one(&whole, &sessions);
    }
    let named = sessions.named_if_readable(&whole)?;
    let OfFolder {
        sessions: all,
        unreadable,
    } = sessions.of_folder(&whole)?;
    let anyway = format!(
        "`{}` ends the old folder's host and keeps its session",
        stop_anyway(folder)
    );
    // The path of a folder that is gone can lead through a link. Then only `named` has it.
    // Each of them once, because every stop is counted.
    let mut hosts = BTreeMap::new();
    for session in named.iter().map(Named::session).chain(&all) {
        hosts.insert(&session.directory, session.is_not_of(&whole));
    }
    for it in &unreadable {
        hosts.insert(&it.directory, it.is_not_of(&whole));
    }
    let (mut has_run, mut another_runs) = (false, false);
    // One that does not end must not keep the others from being asked.
    let mut failed = None;
    for (directory, is_anothers) in &hosts {
        let (said, what) = if yes || !is_anothers {
            (stop_host(directory), &mut has_run)
        } else {
            (background::running(directory), &mut another_runs)
        };
        match said {
            Ok(it) => *what |= it,
            Err(error) => {
                failed.get_or_insert(error);
            }
        }
    }
    let one_is_left = stop_unclear(&sessions, &mut has_run);
    if let Some(error) = failed {
        return Err(error);
    }
    let one_is_left = one_is_left?;
    if !has_run {
        match (&named, unreadable.first()) {
            (Some(Named::Another(session)), _) if !yes => return Err(is_not_its(session, &anyway)),
            (Some(_), _) => {}
            (None, Some(it)) => {
                let its = if another_runs {
                    &*format!(" {anyway}")
                } else {
                    ""
                };
                return Err(refused(format!("{}{its}", it.why)));
            }
            (None, None) => return Err(no_session(folder)),
        }
    }
    if another_runs {
        eprintln!("zrig: a host still runs for another folder that had this name. {anyway}");
    }
    let words = match (has_run, one_is_left) {
        (true, _) => "stopped",
        (false, true) => "no other host is running",
        (false, false) => "no host is running",
    };
    writeln!(io::stdout(), "zrig: {words}")?;
    // Said where `zrig` alone shows what was just stopped.
    if has_run
        && folder.is_none()
        && let Ok(Found::Session(session)) = sessions.find(&whole)
    {
        tell(stopped(&session.directory, is_among(&whole, &sessions)));
    }
    for it in &unreadable {
        eprintln!("zrig: a session of this folder can't be read. {}", it.why);
    }
    Ok(())
}

/// Stops the host of `directory`, and says at once what it has left. Most people who stop a
/// session look here, and not in the session.
fn stop_host(directory: &Path) -> io::Result<bool> {
    let stopped = background::stop(directory)?;
    if stopped && let Some(words) = background::left_behind(directory)? {
        writeln!(io::stdout(), "zrig: {}", harmless(&words))?;
    }
    Ok(stopped)
}

/// For the directory of a session that can't be read and names no folder: ends its host and
/// no other one.
fn stop_one(directory: &Path, sessions: &Sessions) -> io::Result<()> {
    let mut unknown = sessions.of_no_known_folder()?.into_iter();
    let Some(it) = unknown.find(|it| it.directory.file_name() == directory.file_name()) else {
        return Err(refused(
            "that is not a session whose folder is unknown. `zrig list` shows the sessions, and \
             `zrig stop <folder>` ends the host of one",
        ));
    };
    if !background::running(&it.directory)? {
        return writeln!(io::stdout(), "zrig: no host is running");
    }
    agreed(&format!(
        "nobody can tell for which folder this session is, because its file can't be read. {}\n\
         End its host?",
        it.why
    ))?;
    stop_host(&it.directory)?;
    writeln!(io::stdout(), "zrig: stopped")
}

/// Nobody can tell which folder these sessions are for, so only a person can say that such
/// a host has to end. True if one goes on.
fn stop_unclear(sessions: &Sessions, has_run: &mut bool) -> io::Result<bool> {
    let mut one_is_left = false;
    for it in sessions.of_no_known_folder()? {
        match background::running(&it.directory) {
            Ok(false) => continue,
            Ok(true) => {}
            Err(error) => {
                eprintln!("zrig: {}: {error}", it.directory.display());
                one_is_left = true;
                continue;
            }
        }
        let question = format!(
            "a host runs for a session that can't be read, and nobody can tell for which \
             folder. {}\nEnd it too?",
            it.why
        );
        if let Err(why) = agreed(&question) {
            if !somebody_is_there() {
                eprintln!("zrig: {why}");
            }
            one_is_left = true;
        } else {
            *has_run |= stop_host(&it.directory)?;
        }
    }
    Ok(one_is_left)
}

fn stop_anyway(folder: Option<&Path>) -> String {
    let folder = folder.map(|it| format!(" \"{}\"", it.display()));
    format!("zrig stop --yes{}", folder.unwrap_or_default())
}

pub fn phone(folder: Option<&Path>) -> io::Result<()> {
    let session = its_session(folder, "`zrig` asks whether the session goes on here")?;
    let file = background::phone(&session.directory)?.map_err(|why| {
        refused(match why {
            NoPhone::NoHost => {
                "no host is running; `zrig --phone` starts one that a phone can reach"
            }
            NoPhone::Starting => "the host is still starting. Try again in a moment",
            NoPhone::Stopping => {
                "the host is just stopping; `zrig --phone` starts one that a phone can reach"
            }
            NoPhone::NotAllowed => {
                "no phone may connect to this session. Use `zrig stop`, and then `zrig --phone`"
            }
        })
    })?;
    writeln!(io::stdout(), "{}", file.display())
}

pub fn list() -> io::Result<()> {
    let (sessions, unreadable) = background::sessions()?.all()?;
    let mut out = io::stdout().lock();
    if sessions.is_empty() && unreadable.is_empty() {
        return writeln!(out, "zrig: there are no sessions");
    }
    let mut unclear = Vec::new();
    for session in &sessions {
        // One that nobody can tell about must not hide the others.
        let state = match background::running(&session.directory) {
            Ok(true) => "running",
            Ok(false) => "stopped",
            Err(error) => {
                unclear.push(format!("{}: {error}", session.directory.display()));
                "unclear"
            }
        };
        let mut notes = vec![format!("session {}", session.about.number)];
        notes.extend(session.age());
        if !session.is_current_of(&sessions) {
            notes.push("an older one".into());
        }
        match session.place() {
            Place::Same => {}
            Place::Another => notes.push("another folder has this name now".into()),
            Place::Nothing => notes.push("the folder is gone".into()),
        }
        let (folder, notes) = (name(&session.about.folder), notes.join(", "));
        writeln!(
            out,
            "{state}  {:8}  {folder}   ({notes})",
            provider_of(session)
        )?;
    }
    for it in unreadable {
        writeln!(out, "unreadable  {}", it.why)?;
    }
    for why in unclear {
        writeln!(out, "unclear  {why}")?;
    }
    Ok(())
}

/// Goes on in this folder with the session of one that is not there any more.
pub fn move_here(old: &Path) -> io::Result<()> {
    let sessions = background::sessions()?;
    let folder: PathBuf = env::current_dir()?;
    not_among_our_files(&folder, &sessions)?;
    no_unreadable_host(&folder, &sessions)?;
    // This is the session's own folder, under another name.
    let is_its_own = |session: &Session| -> io::Result<bool> {
        let here = sessions.named(&folder)?;
        Ok(matches!(here, Some(Named::Its(it)) if it.directory == session.directory))
    };
    let (session, replaced) = match sessions.named(old)? {
        // By the folder itself: another one can have its path now.
        Some(Named::Its(session))
            if old.is_dir()
                && !is_among(&session.about.folder, &sessions)
                && (session.place() == Place::Same || !is_its_own(&session)?) =>
        {
            return Err(refused(format!(
                "{} is still there, so its session stays there",
                name(old)
            )));
        }
        Some(Named::Its(session)) => (session, false),
        Some(Named::Another(session)) => {
            let replaced = !is_its_own(&session)?;
            (session, replaced)
        }
        None => return Err(no_session(Some(old))),
    };
    if background::running(&session.directory)? {
        let stop = if replaced {
            stop_anyway(Some(old))
        } else if is_its_own(&session)? {
            "zrig stop".into()
        } else {
            format!("zrig stop \"{}\"", old.display())
        };
        return Err(refused(format!(
            "the host of this session still works with the old path. Use `{stop}` first"
        )));
    }
    if replaced {
        agreed(&format!(
            "{} Go on with the old session in {}?",
            is_another(&session),
            name(&folder)
        ))?;
    }
    match sessions.find(&folder)? {
        Found::Nothing { .. } => is_of_another_folder(&folder, &sessions)?,
        Found::Unreadable(why) => return Err(refused(why)),
        Found::Session(_) | Found::Replaced(_) => {}
    }
    not_by_accident(&folder)?;
    sessions.move_to(&session, &folder)?;
    let words = format!("the session goes on in {}. `zrig` opens it", name(&folder));
    writeln!(io::stdout(), "zrig: {words}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RIG-SES-001: a host that is stopping still holds the session, so what `zrig` will
    /// find there is not known yet.
    #[test]
    fn nothing_is_promised_of_a_session_that_cannot_be_read() {
        let (_root, directory) = crate::hold::tests::directory();
        let held = zrig_store::FsDisk::open(&directory).unwrap();
        assert_eq!(
            stopped(&directory, false),
            "zrig: this session has stopped."
        );
        drop(held);
        let empty = "zrig: this session has stopped. Here, `zrig` starts it again.";
        assert_eq!(stopped(&directory, false), empty);
    }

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
            let turn = |id: &str, run: u64, outcome: Option<&str>| serde_json::json!({"id": id, "run": run, "interrupts": [], "outcome": outcome});
            let state = serde_json::json!({
                "actors": [], "items": [], "unsupported": [], "requests": requests,
                "turns": [
                    turn("old", 1, Some("lost")),
                    turn("last", 2, None),
                    turn("lost", 2, Some("lost")),
                ],
                "run": {"id": 2, "label": "x", "status": "ended", "capabilities": {}},
            });
            unanswered(&serde_json::from_value(state).unwrap())
        };
        assert_eq!(count(&[]), 0);
        let left = request("last", "withdrawn", Some("run_ended"));
        let killed = request("last", "pending", None);
        assert_eq!(count(&[left.clone(), killed]), 2);
        // The provider was stopped and closed it itself, which a real Codex sometimes does.
        let closed = request("lost", "withdrawn", Some("provider"));
        assert_eq!(count(&[closed]), 1);
        let settled = [
            request("last", "decided", None),
            request("last", "withdrawn", Some("interrupted")),
            request("last", "withdrawn", Some("provider")),
            request("old", "withdrawn", Some("run_ended")),
            request("old", "withdrawn", Some("provider")),
        ];
        assert_eq!(count(&settled), 0);
    }
}
