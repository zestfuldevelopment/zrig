# Approvals that may expand access

## Decision

An approval never expands the sandbox policy ([architecture](../architecture.md)). An adapter reports whether allowing a request would give the provider more access. It says no only when it can tell, which needs a difference in the provider's own data, shown by a test that forces both cases. Unknown counts as yes. The host refuses such requests and tells the user. M0 offers the user no override, and none has been decided: adding one would change what the architecture requires and needs the project owner's approval.

This rule covers approvals only. A question grants nothing.

Where an adapter's answer depends on having checked a version and host, a provider update makes access unknown, and so refused, until it is checked again. Whether that rule should stay, and how a new version gets checked, is **undecided**.

## Reason

A provider can ask, through an ordinary-looking approval, to run outside its sandbox. In probes, allowing either of two kinds of Codex request created a file in a read-only sandbox. A request to leave the sandbox can be identical to an ordinary one, so every Codex command counts as unknown ([Codex notes](../providers/codex.md#requests-that-expand-access)).

## Rejected

- **Trusting markers alone.** One run used an unmarked request where a marked one was expected.
- **Codex's `granular` policy, which rejects these prompts.** It cannot be combined with asking before each command.
- **Refusing everything whenever the sandbox state is unknown.** Too broad: it would have blocked every request from Claude Code, questions included.
- **Reading Claude Code's sandbox state, or getting network questions, through an undocumented interface.** It could change without notice.

Whether to show such a request with a warning and let the user choose: not recorded as considered.

## Tools that never run in a sandbox

**Not yet marked as working:** the [adapter's notes](../providers/claude-code.md#access) still await review of this judgement. Claude Code's file tools never run in its sandbox, so a missing marker says nothing about them. The interface gives them their own basis for access, and the view has to say so. That basis is never used for the provider's own settings, MCP tools or unknown tools. A probe showed commands leaving Claude Code's sandbox without a marker after an approved settings edit, so such edits count as expanding access.

## Cost

For now no shell command from Codex or Claude Code can be approved through zrig. With Codex, only file changes in the workspace can; Claude Code file edits are [not yet marked as working](../providers/claude-code.md#limits-of-this-prototype). How Codex sessions should run is **undecided** until M1.

## Revisit when

A provider offers a documented, reliable way to tell these requests apart, or a user needs to grant wider access through zrig. The second would also change a requirement.
