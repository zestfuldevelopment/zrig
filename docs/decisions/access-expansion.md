# Approvals that may expand access

## Decision

An approval never expands the sandbox policy ([architecture](../architecture.md)). An adapter reports whether allowing a request would give the provider more access. It says no only when it can tell, and unknown counts as yes. The host refuses such requests by default and tells the user.

## Reason

A provider can ask, through an ordinary-looking approval, to run outside its sandbox. In probes, allowing either of two kinds of Codex request created a file in a read-only sandbox, and one of them carried no marker ([Codex notes](../providers/codex.md#requests-that-expand-access)).

## Rejected

- **Trusting markers alone.** One run used an unmarked request where a marked one was expected.
- **Codex's `granular` policy, which rejects these prompts.** It cannot be combined with asking before each command.

## Cost

Some ordinary work, such as committing or installing packages from the network, cannot be approved through zrig with Codex.

## Revisit when

A provider offers a documented, reliable way to tell these requests apart, or a user needs to grant wider access through zrig. The second would also change a requirement.
