//! Which processes the end of a provider takes with it (RIG-LIFE-001, RIG-AUTH-003).
//!
//! zrig never ends what a person may have started themselves. A name that a process has
//! inherited shows that it came out of a run, and not who started it: it can be a shell in
//! a `tmux` server that a command of the provider once started. So the name ends nothing.
//! These are ended, and nothing else:
//!
//! - what is in the provider's session, and
//! - what hangs on the provider by its parents.
//!
//! Except for what has given somebody a terminal, with all under it: a person may be
//! typing there.
//!
//! Once the provider is gone, its children have other parents. Then the last look at the
//! provider counts, for what still has the parent it had then.

use std::collections::{HashMap, HashSet};

/// What one look gives about a process that is running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Process {
    pub id: i32,
    pub parent: i32,
    pub session: i32,
    /// When it was started, as the system counts. With the ID it names one process.
    pub start: u64,
    /// Its session has a terminal.
    pub terminal: bool,
}

impl Process {
    pub fn key(&self) -> (i32, u64) {
        (self.id, self.start)
    }
}

/// Every process that runs, by its ID. One that has ended is not in it.
#[derive(Default)]
pub(crate) struct Look(HashMap<i32, Process>);

impl FromIterator<Process> for Look {
    fn from_iter<T: IntoIterator<Item = Process>>(all: T) -> Self {
        Self(all.into_iter().map(|one| (one.id, one)).collect())
    }
}

impl Look {
    pub fn get(&self, id: i32) -> Option<&Process> {
        self.0.get(&id)
    }

    pub fn all(&self) -> impl Iterator<Item = &Process> {
        self.0.values()
    }

    /// `from` and everything that hangs on one of them by its parents.
    fn with_all_under(&self, mut from: HashSet<i32>) -> HashSet<i32> {
        let mut children: HashMap<i32, Vec<i32>> = HashMap::new();
        for one in self.all() {
            children.entry(one.parent).or_default().push(one.id);
        }
        let mut next: Vec<i32> = from.iter().copied().collect();
        while let Some(parent) = next.pop() {
            for child in children.get(&parent).into_iter().flatten() {
                if from.insert(*child) {
                    next.push(*child);
                }
            }
        }
        from
    }
}

/// How a process hung on the provider, at the last look at both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Under {
    pub id: i32,
    pub start: u64,
    pub parent: i32,
    pub parent_start: u64,
    /// The parent was one of the provider's own, in its session.
    pub parents_own: bool,
    /// It led a session of its own.
    pub leads: bool,
}

/// What has been seen of one provider.
#[derive(Default)]
pub(crate) struct Record {
    /// What the last look at the running provider would have ended, outside its session.
    pub last: Vec<Under>,
    /// Everything that was ever seen under it, so that nobody is told that nothing is
    /// left while one of these is.
    pub ever: HashSet<(i32, u64)>,
}

/// What a look says about the run of the provider that leads the session `leader`.
pub(crate) struct Found {
    /// To be ended.
    pub ended: Vec<Process>,
    /// Belongs to the run, and is left: somebody has a terminal there.
    pub kept: Vec<Process>,
}

impl Record {
    /// Takes note of a look. One without the provider says nothing about what hung on it,
    /// so the record stays as it was.
    pub fn note(&mut self, look: &Look, leader: i32) {
        let found = self.found(look, leader);
        let under = found.ended.iter().chain(&found.kept);
        self.ever.extend(under.map(Process::key));
        if look.get(leader).is_none() {
            return;
        }
        let outside = found.ended.iter().filter(|one| one.session != leader);
        let how = outside.filter_map(|one| {
            let parent = look.get(one.parent)?;
            Some(Under {
                id: one.id,
                start: one.start,
                parent: parent.id,
                parent_start: parent.start,
                parents_own: parent.session == leader,
                leads: one.session == one.id,
            })
        });
        self.last = how.collect();
    }

    pub fn found(&self, look: &Look, leader: i32) -> Found {
        let own = look.all().filter(|one| one.session == leader);
        let mut run: HashSet<i32> = own.map(|one| one.id).collect();
        if look.get(leader).is_some() {
            run.insert(leader);
            run = look.with_all_under(run);
        } else {
            // Its children have other parents by now. What counts is how they hung on it.
            let still = self.last.iter().filter(|then| {
                let one = look.get(then.id).filter(|one| one.start == then.start);
                one.is_some_and(|one| {
                    let same = |parent: &Process| parent.start == then.parent_start;
                    let has_it =
                        one.parent == then.parent && look.get(one.parent).is_some_and(same);
                    // The provider's own go with it, and leave their children to others.
                    has_it || then.parents_own
                })
            });
            run.extend(still.map(|then| then.id));
            // What a command starts stays in its session. A command that ran at the last
            // look can have ended with the provider, before anybody saw what it had started.
            let commands = self.last.iter().filter(|then| {
                let is_another = |one: &Process| one.start != then.start;
                then.parents_own && then.leads && !look.get(then.id).is_some_and(is_another)
            });
            let commands: HashSet<i32> = commands.map(|then| then.id).collect();
            let in_one = look.all().filter(|one| commands.contains(&one.session));
            run.extend(in_one.map(|one| one.id));
        }
        // Whoever has started a session with a terminal, and is not the provider's own, has
        // given that terminal to somebody.
        let terminals = look.with_all_under(run.clone());
        let givers = terminals.iter().filter_map(|id| {
            let one = look.get(*id)?;
            if one.session != one.id || !one.terminal {
                return None;
            }
            let giver = look.get(one.parent)?;
            (run.contains(&giver.id) && giver.session != leader).then_some(giver.id)
        });
        let kept = look.with_all_under(givers.collect());
        let pick = |ids: Vec<i32>| ids.iter().filter_map(|id| look.get(*id).copied()).collect();
        Found {
            ended: pick(run.difference(&kept).copied().collect()),
            kept: pick(kept.into_iter().collect()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROVIDER: i32 = 10;

    /// ID, parent and session. It was started at its ID, and has no terminal.
    fn process(id: i32, parent: i32, session: i32) -> Process {
        Process {
            id,
            parent,
            session,
            start: u64::from(id.unsigned_abs()),
            terminal: false,
        }
    }

    fn with_terminal(id: i32, parent: i32) -> Process {
        Process {
            terminal: true,
            ..process(id, parent, id)
        }
    }

    fn look(all: &[Process]) -> Look {
        all.iter().copied().collect()
    }

    fn ids(all: &[Process]) -> Vec<i32> {
        let mut ids: Vec<_> = all.iter().map(|one| one.id).collect();
        ids.sort_unstable();
        ids
    }

    /// The provider is a script that has started the real program, 11. That has a tool
    /// server, 12, and runs a command in a session of its own, 20 and 21. The person's own
    /// shell is 90, and 1 is the system.
    fn running() -> Vec<Process> {
        vec![
            process(1, 0, 1),
            process(PROVIDER, 2, PROVIDER),
            process(11, PROVIDER, PROVIDER),
            process(12, 11, PROVIDER),
            process(20, 11, 20),
            process(21, 20, 20),
            process(90, 1, 90),
        ]
    }

    #[test]
    fn it_ends_what_is_in_the_session_or_hangs_on_the_provider() {
        let found = Record::default().found(&look(&running()), PROVIDER);
        assert_eq!(ids(&found.ended), [10, 11, 12, 20, 21]);
        assert_eq!(ids(&found.kept), [] as [i32; 0]);
    }

    /// RIG-LIFE-001, RIG-AUTH-003: a command has started a server, which has left its
    /// parents, and the person works in it.
    #[test]
    fn a_server_that_has_left_and_what_is_in_it_stay() {
        let mut all = running();
        all.extend([
            process(30, 1, 30),
            with_terminal(31, 30),
            process(32, 31, 31),
        ]);
        let mut record = Record::default();
        record.note(&look(&all), PROVIDER);
        assert_eq!(
            ids(&record.found(&look(&all), PROVIDER).ended),
            [10, 11, 12, 20, 21]
        );
    }

    /// The same, while a command still runs the server.
    #[test]
    fn what_has_given_somebody_a_terminal_stays_with_all_under_it() {
        let mut all = running();
        // 22 is the server, 31 the shell in its pane, and 32 what the person runs there.
        all.extend([
            process(22, 21, 20),
            with_terminal(31, 22),
            process(32, 31, 31),
        ]);
        let found = Record::default().found(&look(&all), PROVIDER);
        assert_eq!(ids(&found.ended), [10, 11, 12, 20, 21]);
        assert_eq!(ids(&found.kept), [22, 31, 32]);
    }

    /// The provider's own terminals are made by it, also if it is a script that has
    /// started the program that makes them.
    #[test]
    fn a_terminal_that_the_provider_made_is_its_own() {
        let mut all = running();
        all.extend([
            with_terminal(40, PROVIDER),
            with_terminal(41, 11),
            process(42, 41, 41),
        ]);
        let found = Record::default().found(&look(&all), PROVIDER);
        assert_eq!(ids(&found.ended), [10, 11, 12, 20, 21, 40, 41, 42]);
    }

    /// RIG-LIFE-001: the provider was killed between two looks.
    #[test]
    fn once_the_provider_is_gone_the_last_look_counts() {
        let mut record = Record::default();
        record.note(&look(&running()), PROVIDER);
        // The provider and the program have gone, and the system has taken their children.
        // Since the look, the command has started 23, and another command 50.
        let after = look(&[
            process(1, 0, 1),
            process(12, 1, PROVIDER),
            process(20, 1, 20),
            process(21, 20, 20),
            process(23, 21, 20),
            process(50, 1, 50),
            process(90, 1, 90),
        ]);
        record.note(&after, PROVIDER);
        // 23 is in the command that was seen. 50 is a command that nobody has seen.
        assert_eq!(ids(&record.found(&after, PROVIDER).ended), [12, 20, 21, 23]);
        assert!(record.ever.contains(&(20, 20)));
    }

    #[test]
    fn once_the_provider_is_gone_what_has_left_its_parent_stays() {
        let mut record = Record::default();
        record.note(&look(&running()), PROVIDER);
        // 21 has left the command, which goes on.
        let left = look(&[process(20, 1, 20), process(21, 1, 21)]);
        assert_eq!(ids(&record.found(&left, PROVIDER).ended), [20]);
        // 21 has made a session of its own since.
        let own = look(&[process(21, 1, 21)]);
        assert_eq!(ids(&record.found(&own, PROVIDER).ended), [] as [i32; 0]);
    }

    /// RIG-LIFE-001: the command's shell has ended with the provider.
    #[test]
    fn what_is_left_of_a_command_that_ran_at_the_last_look_is_ended() {
        let mut record = Record::default();
        record.note(&look(&running()), PROVIDER);
        // 22 has been started since that look.
        let alone = look(&[process(21, 1, 20), process(22, 1, 20)]);
        assert_eq!(ids(&record.found(&alone, PROVIDER).ended), [21, 22]);
        // At the last look, the shell had ended already: then 21 may well be meant to go on.
        let mut all = running();
        all.retain(|one| one.id != 20 && one.id != 21);
        all.push(process(21, 1, 20));
        record.note(&look(&all), PROVIDER);
        assert_eq!(ids(&record.found(&alone, PROVIDER).ended), [] as [i32; 0]);
    }

    /// RIG-AUTH-003: also nothing in a session whose number another process leads by now.
    #[test]
    fn a_number_that_another_process_has_by_now_is_left_alone() {
        let mut record = Record::default();
        record.note(&look(&running()), PROVIDER);
        let later = |id, parent, session| Process {
            start: 1000,
            ..process(id, parent, session)
        };
        // 20 is another one, and so is the parent that 21 had.
        let after = look(&[later(20, 1, 20), process(21, 20, 20)]);
        assert_eq!(ids(&record.found(&after, PROVIDER).ended), [] as [i32; 0]);
    }
}
