//! Running many seeds, and planting bugs.

use std::collections::BTreeMap;
use std::ops::Range;

use crate::check::{Case, Invariant, Violation};
use crate::fact::Fact;
use crate::standin::{Bugs, Mangle, Plant, Standin};
use crate::world::{self, ClientPlant, Counts, Fault, Outcome};

/// The seeds CI runs on every change.
pub const FIXED_SEEDS: Range<u64> = 0..2_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bug {
    Host(Plant),
    Client(ClientPlant),
    Log(Mangle),
}

/// Each planted bug with the invariant that must catch it.
pub const BUGS: &[(Bug, Invariant)] = {
    use Bug::{Client, Host};
    use ClientPlant::*;
    use Invariant::*;
    use Plant::*;
    &[
        (Host(PublishBeforeSync), DurableFirst),
        (Host(DispatchBeforeSync), DurableFirst),
        (Host(ForgetIntents), Settled),
        (Host(AssumeDelivered), OneDispatch),
        (Host(ExitKeepsRequests), RequestsEnd),
        (Host(SkipRecoverySync), DurableFirst),
        (Host(SyncWithoutRewrite), DurableFirst),
        (Host(IgnoreSyncFailure), DurableFirst),
        (Host(LoseLastRecord), HistoryKept),
        (Host(ForgetCommands), OneResult),
        (Host(Redispatch), OneDispatch),
        (Host(DecideTwice), OneDecision),
        (Host(IgnoreRevision), ValidDecision),
        (Host(KeepRevokedConnection), SilentAfterRevocation),
        (Host(AcceptRevokedCommand), NoCommandAfterRevocation),
        (Host(RevealResult), OneResult),
        (Host(IgnoreTurn), TrueOutput),
        (Host(RepeatItems), TrueOutput),
        (Host(LeaveRequestsOpen), RequestsEnd),
        (Host(InterruptKeepsRequests), RequestsEnd),
        (Host(DropOutput), OutputKept),
        (Host(SilentRetry), Progress),
        (Host(SkipOnResume), Converges),
        (Host(AcceptStaleDecision), ValidDecision),
        (Host(WithdrawInsteadOfDecide), Effective),
        (Host(ForgetRevocation), Effective),
        (Host(DispatchToWrongRun), OneDispatch),
        (Host(DropDecisions), Settled),
        (Host(StartBeforeLog), OneStart),
        (Host(SwapToolOutcome), TrueOutput),
        (Host(InventOption), TrueOutput),
        (Host(LoseRequest), OutputKept),
        (Host(LoseTurnEnd), OutputKept),
        (Host(EndTurnEarly), Justified),
        (Host(WithdrawUnasked), Justified),
        (Host(GiveUpAtOnce), Justified),
        (Host(PretendAck), TrueOutput),
        (Host(LoseAck), OutputKept),
        (Host(RepeatAck), TrueOutput),
        (Host(RecordRejectedPrompt), Private),
        (Host(RecordSecret), Private),
        (Client(ApplyDuplicates), Converges),
        (Client(IgnoreGaps), Converges),
    ]
};

impl Bug {
    pub fn name(self) -> String {
        match self {
            Bug::Host(p) => format!("{p:?}"),
            Bug::Client(p) => format!("{p:?}"),
            Bug::Log(Mangle::Drop(kind)) => format!("Drop:{kind}"),
            Bug::Log(Mangle::Double(kind)) => format!("Double:{kind}"),
            Bug::Log(Mangle::Alter(kind, field)) => format!("Alter:{kind}.{field}"),
        }
    }

    /// Every kind of fact lost or recorded twice, and every field wrong.
    pub fn mangles() -> impl Iterator<Item = Self> {
        let kinds = Fact::KINDS.iter();
        let whole = kinds.flat_map(|kind| [Mangle::Drop(kind), Mangle::Double(kind)]);
        let fields = Fact::FIELDS.iter();
        let fields = fields.map(|(kind, field)| Mangle::Alter(kind, field));
        whole.chain(fields).map(Bug::Log)
    }

    pub fn from_name(name: &str) -> Option<Self> {
        let listed = BUGS.iter().map(|(b, _)| *b);
        let all = listed.chain([Bug::Host(Plant::Unseeded)]);
        let all = all.chain(Self::mangles());
        all.into_iter().find(|b| b.name() == name)
    }
}

pub fn run(seed: u64, bug: Option<Bug>, keep_log: bool) -> Outcome {
    let (mut host, mut client) = (Bugs::default(), None);
    match bug {
        Some(Bug::Host(p)) => host.plant = Some(p),
        Some(Bug::Client(p)) => client = Some(p),
        Some(Bug::Log(m)) => host.mangle = Some(m),
        None => {}
    }
    world::run::<Standin>(seed, &host, client, keep_log)
}

#[derive(Debug)]
pub struct Failure {
    pub seed: u64,
    pub bug: Option<Bug>,
    pub violation: Violation,
}

impl Failure {
    /// One line that replays this failure and prints its log.
    pub fn reproduce(&self) -> String {
        let plant = self
            .bug
            .map(|b| format!(" --plant {}", b.name()))
            .unwrap_or_default();
        format!(
            "cargo run -q -p zrig-sim -- --seed {}{plant} --log",
            self.seed
        )
    }
}

#[derive(Debug, Default)]
pub struct Report {
    pub seeds: u64,
    pub events: u64,
    pub faults: Counts,
    pub cases: BTreeMap<Case, u64>,
    pub failures: Vec<Failure>,
}

impl Report {
    pub fn never_hit(&self) -> Vec<Fault> {
        let hit = |f: &Fault| self.faults.contains_key(f);
        Fault::ALL.iter().copied().filter(|f| !hit(f)).collect()
    }

    pub fn never_came_up(&self) -> Vec<Case> {
        let known = |c: &Case| self.cases.contains_key(c);
        Case::ALL.iter().copied().filter(|c| !known(c)).collect()
    }

    fn add(&mut self, seed: u64, bug: Option<Bug>, outcome: Outcome, max_failures: usize) {
        self.seeds += 1;
        self.events += outcome.events as u64;
        for (fault, n) in outcome.faults {
            *self.faults.entry(fault).or_default() += n;
        }
        for (case, n) in outcome.cases {
            *self.cases.entry(case).or_default() += n;
        }
        if let Some(violation) = outcome.violation
            && self.failures.len() < max_failures
        {
            self.failures.push(Failure {
                seed,
                bug,
                violation,
            });
        }
    }
}

/// Most threads a sweep uses. Other work shares the machines this runs on.
const MAX_JOBS: usize = 6;
const BATCH: u64 = 240;

/// Run `seeds`, stopping once `max_failures` have been found. Threads only
/// share out the seeds, so the report does not depend on how many there are.
pub fn sweep(seeds: Range<u64>, bug: Option<Bug>, max_failures: usize) -> Report {
    let jobs = std::thread::available_parallelism().map_or(1, |n| n.get().min(MAX_JOBS)) as u64;
    let mut report = Report::default();
    let mut start = seeds.start;
    while start < seeds.end && report.failures.len() < max_failures {
        let end = seeds.end.min(start.saturating_add(BATCH));
        let batch = std::thread::scope(|scope| {
            let share = |job| {
                move || {
                    let mine = (start..end).skip(job as usize).step_by(jobs as usize);
                    mine.map(|seed| (seed, run(seed, bug, false)))
                        .collect::<Vec<_>>()
                }
            };
            let workers: Vec<_> = (0..jobs).map(|job| scope.spawn(share(job))).collect();
            let done = workers.into_iter().map(|w| w.join());
            done.flat_map(|r| r.unwrap_or_else(|e| std::panic::resume_unwind(e)))
                .collect::<std::collections::BTreeMap<_, _>>()
        });
        for (seed, outcome) in batch {
            report.add(seed, bug, outcome, max_failures);
        }
        start = end;
    }
    report
}
