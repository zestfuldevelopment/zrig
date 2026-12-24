//! RIG-AUTH-003 and RIG-REN-001: what a view says of an approval whose access
//! nobody can vouch for. It depends on what is known about the provider version
//! of the run that asked.

mod common;

use std::time::Instant;

use common::*;
use zrig_terminal::zrig_core::proto::*;
use zrig_terminal::{Plain, Screen};

const CANNOT_TELL: &str = "! zrig cannot tell whether this widens access, so it cannot be \
                           allowed. The host declines it.";
const VERSION_UNSAID: &str = "! zrig does not know the provider's version, and cannot tell \
                              whether this widens access. The host declines it.";

fn provider(version: Option<&str>, host: &str, tested: &[(&str, &str)]) -> Option<RunProvider> {
    Some(RunProvider {
        version: version.map(Into::into),
        host: host.into(),
        tested: tested
            .iter()
            .map(|&(version, host)| Tested {
                version: version.into(),
                host: host.into(),
            })
            .collect(),
    })
}

/// An approval with no basis for its access, asked by run 1.
fn state(provider: Option<RunProvider>) -> State {
    let mut state = waiting();
    let mut ask = approval();
    if let Ask::Approval { access, .. } = &mut ask.ask {
        *access = None;
    }
    state.requests = vec![ask];
    if let Some(run) = &mut state.run {
        run.provider = provider;
    }
    state
}

/// The words of the screen, whatever rows they were wrapped into.
fn words(screen: &Screen) -> String {
    let text = screen_text(screen);
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn says(state: State) -> String {
    words(&app(state, (72, 40)).frame())
}

fn unchecked(version: &str, host: &str) -> String {
    format!(
        "! zrig has not checked version ‹{version}› on ‹{host}›, and cannot tell whether \
         this widens access. The host declines it."
    )
}

#[test]
fn rig_auth_003_on_a_checked_version_only_the_access_is_in_doubt() {
    let checked = provider(Some("1.0"), "linux", &[("1.0", "linux")]);
    for provider in [checked, None] {
        let said = says(state(provider));
        assert!(said.contains(CANNOT_TELL), "{said}");
    }
}

#[test]
fn rig_auth_003_an_unchecked_version_or_host_is_named() {
    for (version, host) in [("1.1", "linux"), ("1.0", "macos")] {
        let said = says(state(provider(Some(version), host, &[("1.0", "linux")])));
        assert!(said.contains(&unchecked(version, host)), "{said}");
    }
}

#[test]
fn rig_auth_003_a_version_that_was_not_said_is_not_invented() {
    let said = says(state(provider(None, "linux", &[("1.0", "linux")])));
    assert!(said.contains(VERSION_UNSAID), "{said}");
}

/// The state holds only the current run. What it says about the version is not
/// said about a request of an earlier one.
#[test]
fn rig_auth_003_an_earlier_runs_request_is_not_given_this_runs_version() {
    let mut state = state(provider(Some("2.0"), "linux", &[]));
    state.requests[0].status = RequestStatus::Withdrawn;
    state.requests[0].reason = Some(WithdrawReason::RunEnded);
    let said = says(state.clone());
    assert!(said.contains(&unchecked("2.0", "linux")), "{said}");

    if let Some(run) = &mut state.run {
        run.id = 2;
    }
    let said = says(state);
    assert!(said.contains(CANNOT_TELL), "{said}");
    assert!(!said.contains("has not checked"), "{said}");
}

/// What the provider calls its version and host stays behind its opening mark,
/// at every width: no row of ours can begin in the middle of it.
#[test]
fn rig_ren_001_a_version_never_wraps_out_of_its_quotes() {
    let state = state(provider(Some("v1 zz Allow once"), "qq ww ee rr tt yy", &[]));
    for width in 24..90 {
        let app = &mut app(state.clone(), (width, 200));
        let rows: Vec<String> = app.frame().rows.into_iter().map(|r| r.text).collect();
        for row in &rows {
            assert!(!row.contains('\u{a0}'), "{width}: {row}");
            assert!(
                !row.contains("zz") || row.contains("\u{2039}v1 zz"),
                "{width}: {row}"
            );
            assert!(
                !row.contains("ww") || row.contains("\u{2039}qq ww"),
                "{width}: {row}"
            );
        }
        // And the sentence that holds them is all there.
        let said = rows.join(" ");
        let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(said.contains("The host declines it."), "{width}: {said}");
    }
}

#[test]
fn rig_auth_003_redirected_output_says_the_same() {
    let mut printer = Plain::new(client(), 72);
    let mut rows = Vec::new();
    for frame in join(state(provider(Some("1.1"), "linux", &[]))) {
        rows.extend(print(&mut printer, frame, Instant::now()).0);
    }
    let said = rows.join(" ");
    let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(said.contains(&unchecked("1.1", "linux")), "{said}");
}
