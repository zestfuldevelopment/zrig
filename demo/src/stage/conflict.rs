//! Two clients answer one request in opposite ways (RIG-CMD-002).

use super::{PHONE, Stage, TERMINAL, pending};
use crate::script::{CASES, QUESTION};
use zrig_core::proto::{
    Answer, Ask, Command, CommandBody, Decide, Effect, Outcome, QuestionAnswer, Reason, Request,
};

/// The client that answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Who {
    Desk,
    Phone,
}

impl Who {
    fn name(self) -> &'static str {
        match self {
            Self::Desk => "the desk",
            Self::Phone => "the phone",
        }
    }

    fn actor(self) -> &'static str {
        match self {
            Self::Desk => TERMINAL,
            Self::Phone => PHONE,
        }
    }

    fn other(self) -> Self {
        match self {
            Self::Desk => Self::Phone,
            Self::Phone => Self::Desk,
        }
    }
}

/// How the two answers get to the host.
#[derive(Clone, Copy)]
enum Case {
    /// One right after the other, without waiting.
    AtOnce,
    /// This one's answer is committed before the other one's is sent.
    First(Who),
    /// This one loses its connection before its answer is sent, and its
    /// replica sends it after reconnecting. The other one answers meanwhile.
    Late(Who),
}

/// Every case, and whether the desk is the one that allows. The phone always
/// answers the opposite.
const APPROVALS: [(Case, bool); CASES] = [
    (Case::AtOnce, true),
    (Case::First(Who::Desk), true),
    (Case::First(Who::Phone), false),
    (Case::Late(Who::Phone), false),
    (Case::Late(Who::Desk), false),
];

/// What the desk and the phone answer to the question.
const PORTS: [&str; 2] = ["8080", "9090"];

impl Stage {
    pub fn opposite_decisions(&mut self) -> Result<String, String> {
        let before = self.sent.runs;
        let mut first = None;
        for (case, desk_allows) in APPROVALS {
            let allows = |who| (who == Who::Desk) == desk_allows;
            let winner = self.contest(case, |request, who| allowed(request, allows(who)))?;
            first.get_or_insert(winner);
            if allows(winner) {
                self.sent.runs += 1;
            }
            self.counted()?;
        }
        let ran = self.sent.runs - before;
        let first = first.ok_or("no case")?.name();
        Ok(format!(
            "{CASES} approvals, each answered allow by one and deny by the other (at once, the \
             desk first, the phone first, and each side's answer sent only after it had \
             reconnected): every time one answer was committed, the other rejected as already \
             decided, both views showed the same and the provider got one. At once, {first} won. \
             `make install` ran {ran} times, as often as an allow was committed"
        ))
    }

    pub fn question(&mut self) -> Result<String, String> {
        let mut first = None;
        for (case, _) in APPROVALS {
            let winner = self.contest(case, |request, who| {
                port(request, PORTS[usize::from(who == Who::Phone)])
            })?;
            first.get_or_insert(winner);
            self.counted()?;
        }
        let first = first.ok_or("no case")?;
        let port = PORTS[usize::from(first == Who::Phone)];
        Ok(format!(
            "\"{QUESTION}\", asked {CASES} times and answered 8080 at the desk and 9090 on the \
             phone, in the same orders: every time one answer was committed and shown by both. At \
             once, {} won with {port}",
            first.name()
        ))
    }

    /// One turn with one request, which both answer from the same state. Returns
    /// whose answer was committed.
    fn contest(
        &mut self,
        case: Case,
        answer: impl Fn(&Request, Who) -> Result<Answer, String>,
    ) -> Result<Who, String> {
        self.ask_for_work()?;
        let open = |replica: &zrig_core::Replica| {
            *replica.sync() == zrig_core::Sync::Live && pending(replica.state()).is_some()
        };
        self.terminal.until("a request", open)?;
        let head = self.terminal.cursor();
        let phone = self.phone.as_mut().ok_or("no phone")?;
        phone.until("the same request", |replica| {
            open(replica) && replica.cursor().is_some_and(|c| c.sequence >= head)
        })?;
        let request = pending(phone.state()).ok_or("no request")?.clone();
        if pending(self.terminal.state()) != Some(&request) {
            return Err("the two are not asked the same".into());
        }
        let decide = |who| {
            Ok::<_, String>(CommandBody::Decide(Decide {
                request: request.id.clone(),
                revision: request.revision,
                digest: request.digest.clone(),
                answer: answer(&request, who)?,
            }))
        };
        let desk = self.terminal.prepare(decide(Who::Desk)?)?;
        let mobile = phone.prepare(decide(Who::Phone)?)?;
        let (desk, mobile) = self.race(case, &desk, &mobile)?;

        let lost = Some(Outcome::Rejected {
            reason: Reason::AlreadyDecided,
        });
        let won = Some(Outcome::Accepted);
        let winner = match (&desk, &mobile) {
            (a, b) if *a == won && *b == lost => Who::Desk,
            (a, b) if *a == lost && *b == won => Who::Phone,
            _ => return Err(format!("the desk got {desk:?}, the phone {mobile:?}")),
        };
        let expected = match case {
            Case::AtOnce => winner,
            Case::First(who) => who,
            Case::Late(who) => who.other(),
        };
        if winner != expected {
            return Err(format!("{} won out of turn", winner.name()));
        }
        self.finished()?;
        let state = self.terminal.state();
        let decided = state.requests.iter().find(|r| r.id == request.id);
        let decision = decided.and_then(|r| r.decision.as_ref());
        let by = decision.map(|d| (d.by.as_str(), &d.answer));
        if by != Some((winner.actor(), &answer(&request, winner)?)) {
            return Err(format!("{} won, and the state says {by:?}", winner.name()));
        }
        self.sent.answers += 1;
        Ok(winner)
    }

    /// Delivers both answers as the case says, and returns what each was told.
    fn race(
        &mut self,
        case: Case,
        desk: &Command,
        mobile: &Command,
    ) -> Result<(Option<Outcome>, Option<Outcome>), String> {
        let terminal = &mut self.terminal;
        let phone = self.phone.as_mut().ok_or("no phone")?;
        match case {
            Case::AtOnce => {
                terminal.deliver(desk)?;
                phone.deliver(mobile)?;
                Ok((terminal.answered(desk)?, phone.answered(mobile)?))
            }
            Case::First(Who::Desk) => {
                terminal.deliver(desk)?;
                let first = terminal.answered(desk)?;
                phone.deliver(mobile)?;
                Ok((first, phone.answered(mobile)?))
            }
            Case::First(Who::Phone) => {
                phone.deliver(mobile)?;
                let first = phone.answered(mobile)?;
                terminal.deliver(desk)?;
                Ok((terminal.answered(desk)?, first))
            }
            // The one that reconnects has its replica send the answer.
            Case::Late(Who::Desk) => {
                terminal.disconnect();
                phone.deliver(mobile)?;
                let first = phone.answered(mobile)?;
                terminal.reconnect(self.terminal_target.clone())?;
                Ok((terminal.answered(desk)?, first))
            }
            Case::Late(Who::Phone) => {
                phone.disconnect();
                terminal.deliver(desk)?;
                let first = terminal.answered(desk)?;
                phone.reconnect(self.phone_target.clone())?;
                Ok((first, phone.answered(mobile)?))
            }
        }
    }
}

/// The option of an approval that allows, or the one that does not.
pub(super) fn allowed(request: &Request, allow: bool) -> Result<Answer, String> {
    let Ask::Approval { options, .. } = &request.ask else {
        return Err("the request is not an approval".into());
    };
    let effect = if allow { Effect::Allow } else { Effect::Deny };
    let option = options.iter().find(|option| option.effect == effect);
    Ok(Answer::Option {
        option: option.ok_or("no such option")?.id.clone(),
    })
}

fn port(request: &Request, port: &str) -> Result<Answer, String> {
    let Ask::Question { questions } = &request.ask else {
        return Err("the request is not a question".into());
    };
    let question = questions.first().ok_or("no question")?;
    if question.prompt != QUESTION {
        return Err(format!("the question is {:?}", question.prompt));
    }
    Ok(Answer::Answers {
        answers: vec![QuestionAnswer {
            question: question.id.clone(),
            values: vec![port.into()],
        }],
    })
}
