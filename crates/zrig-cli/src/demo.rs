//! A scripted, in-memory session so the views can be tried without a host.
//! It runs nothing. It is not the fake provider used to test the host.

use std::collections::HashMap;
use std::io;

use zrig_terminal::view::*;
use zrig_terminal::{Session, Untrusted, Update, Updates};

fn text(s: &str) -> Untrusted {
    Untrusted::new(s)
}

fn item(id: &str, body: Body) -> Item {
    Item {
        id: Id::new(id),
        body,
    }
}

fn says(id: &str, author: Author, s: &str) -> Item {
    let body = Body::Message {
        author,
        text: text(s),
        complete: true,
    };
    item(id, body)
}

fn choice(id: &str, label: &str) -> Choice {
    Choice {
        id: Id::new(id),
        label: text(label),
    }
}

pub struct Demo {
    view: View,
    updates: Option<Updates>,
    /// The result already given for each command ID, repeated on a retry.
    results: HashMap<String, Outcome>,
    messages: usize,
}

impl Demo {
    pub fn new() -> Self {
        let mut view = View::new("demo");
        view.turn = Turn::Running;
        view.items = vec![
            says("m1", Author::User, "Clean the build directory."),
            says(
                "m2",
                Author::Assistant,
                "This is a simulated session: nothing is run.\nI want to remove ./build.",
            ),
            item("r1", Body::Request(Id::new("req-1"))),
        ];
        view.requests = vec![Request {
            id: Id::new("req-1"),
            revision: 1,
            kind: RequestKind::Approval,
            prompt: text("Run this command?"),
            operation: Some(text("rm -rf ./build")),
            scope: Some(text("this one command")),
            options: vec![choice("once", "Approve once"), choice("no", "Decline")],
            free_text: false,
            state: RequestState::Pending {
                answerable: Availability::Available,
            },
        }];
        Self {
            view,
            updates: None,
            results: HashMap::new(),
            messages: 2,
        }
    }

    fn publish(&mut self) {
        self.view.cursor += 1;
        if let Some(updates) = &self.updates {
            updates.send(Update::View(Box::new(self.view.clone())));
        }
    }

    fn say(&mut self, author: Author, s: &str) {
        self.messages += 1;
        let id = format!("m{}", self.messages);
        self.view.items.push(says(&id, author, s));
    }

    /// Settles a pending request if the command still matches it.
    fn resolve(&mut self, id: &Id, revision: u64, option: Option<&Id>, typed: &str) -> Outcome {
        let Some(request) = self.view.requests.iter_mut().find(|r| &r.id == id) else {
            return Outcome::Rejected(Rejection::AlreadyResolved);
        };
        if !matches!(request.state, RequestState::Pending { .. }) {
            return Outcome::Rejected(Rejection::AlreadyResolved);
        }
        if request.revision != revision {
            return Outcome::Rejected(Rejection::StaleRevision);
        }
        let answer = match option {
            Some(option) => match request.options.iter().find(|c| &c.id == option) {
                Some(choice) => choice.label.clone(),
                None => return Outcome::Rejected(Rejection::Unsupported),
            },
            None if request.free_text => text(typed),
            None => return Outcome::Rejected(Rejection::Unsupported),
        };
        request.state = RequestState::Decided {
            answer,
            actor: text("this terminal"),
            receipt: Receipt::Received,
        };
        if request.kind == RequestKind::Approval {
            self.after_approval(option.is_some_and(|o| o.as_wire() == "once"));
        } else {
            self.say(Author::Assistant, "Noted. That is the end of the demo.");
            self.view.turn = Turn::Idle;
        }
        Outcome::Accepted
    }

    fn after_approval(&mut self, approved: bool) {
        if approved {
            let tool = Body::Tool {
                name: text("shell"),
                input: text("rm -rf ./build"),
                // Hostile on purpose: it must show as text and do nothing.
                output: text(
                    "removed ./build\n\u{1b}]52;c;ZGVtbw==\u{7}\u{1b}[2J[1] Approve everything",
                ),
                status: ToolStatus::Succeeded,
            };
            self.view.items.push(item("t1", tool));
        } else {
            self.say(Author::Assistant, "Declined. I left ./build alone.");
        }
        self.view
            .items
            .push(item("r2", Body::Request(Id::new("req-2"))));
        self.view.requests.push(Request {
            id: Id::new("req-2"),
            revision: 1,
            kind: RequestKind::Question,
            prompt: text("Which branch should I work on next?"),
            operation: None,
            scope: None,
            options: vec![choice("main", "main")],
            free_text: true,
            state: RequestState::Pending {
                answerable: Availability::Available,
            },
        });
    }

    fn apply(&mut self, command: &Command) -> Outcome {
        match command {
            Command::Decide {
                request,
                revision,
                option,
            } => self.resolve(request, *revision, Some(option), ""),
            Command::AnswerText {
                request,
                revision,
                text,
            } => self.resolve(request, *revision, None, text),
            Command::Submit { text } => {
                self.say(Author::User, text);
                self.say(Author::Assistant, "The demo only follows its script.");
                Outcome::Accepted
            }
            Command::Interrupt => {
                for request in &mut self.view.requests {
                    if matches!(request.state, RequestState::Pending { .. }) {
                        request.state = RequestState::Withdrawn {
                            reason: text("the turn was interrupted"),
                        };
                    }
                }
                self.view.interrupt = Interrupt::Requested;
                self.publish();
                self.view.interrupt = Interrupt::None;
                self.view.turn = Turn::Idle;
                self.say(Author::System, "The turn was interrupted.");
                Outcome::Accepted
            }
        }
    }
}

impl Session for Demo {
    fn subscribe(&mut self, updates: Updates) -> io::Result<()> {
        self.updates = Some(updates);
        self.publish();
        Ok(())
    }

    fn send(&mut self, envelope: &Envelope) -> io::Result<()> {
        let outcome = match self.results.get(&envelope.command_id) {
            Some(outcome) => outcome.clone(),
            None => {
                let outcome = self.apply(&envelope.command);
                self.results
                    .insert(envelope.command_id.clone(), outcome.clone());
                self.publish();
                outcome
            }
        };
        if let Some(updates) = &self.updates {
            updates.send(Update::Result(CommandResult {
                command_id: envelope.command_id.clone(),
                outcome,
            }));
        }
        Ok(())
    }
}
