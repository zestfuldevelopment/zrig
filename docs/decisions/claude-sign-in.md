# Claude sign-in

Decided 2026-12-22 by the project owner.

## Decision

- zrig launches the user's own unmodified Claude Code and never handles its credentials.
- API keys and supported cloud providers are the documented route.
- zrig makes no claim about Claude subscriptions, in documentation, the program or marketing, until Anthropic confirms it in writing. It does not block a subscription sign-in and does not advertise it.

## Reason

Anthropic's page [Claude Code legal and compliance](https://code.claude.com/docs/en/legal-and-compliance), read 2026-12-22 and showing no date, says developers building products on Claude "should use API key authentication through Claude Console or a supported cloud provider."

The same page also says its restrictions do not "prevent an end user from signing in to the unmodified Claude Code binary with their own Claude subscription". It does not name a local tool like zrig. Whether that sentence covers zrig is **unconfirmed**, so zrig makes no claim.

On the other side, it says Anthropic "does not permit third-party developers to offer Claude.ai login into their own applications, or to route requests through Free, Pro, Max, or Ultra plan credentials on behalf of their users."

It also says that "preinstalling or running Claude Code in your products or services" requires the Commercial Terms, and that no built-in sign-in method may be removed or restricted. Whether launching the user's own installed copy falls under that is **unconfirmed**.

The [adapter's notes](../providers/claude-code.md#terms) quote the published terms.

## Rejected

- **Refusing to start on a subscription sign-in.** Lowest risk, but it shuts out people who have only a subscription. It may also conflict with the condition that no built-in sign-in method be restricted.
- **Advertising subscription use now.** Most attractive, but it relies on a reading of the terms that Anthropic has not confirmed.

## Revisit when

Anthropic answers in writing, or its terms change.
