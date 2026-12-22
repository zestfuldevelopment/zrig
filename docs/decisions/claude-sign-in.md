# Claude sign-in

Decided 2026-12-22 by the project owner.

## Decision

- zrig launches the user's own unmodified Claude Code and never handles its credentials.
- API keys and supported cloud providers are the documented route.
- zrig makes no claim about Claude subscriptions, in documentation, the program or marketing, until Anthropic's answer is in writing. It does not block a subscription sign-in and does not advertise it.

## Reason

Anthropic's published terms point third-party developers to API keys. They do not address a local tool that launches a user's own signed-in Claude Code. Whether subscription use is allowed is **unconfirmed**.

## Rejected

Other options considered are not recorded here.

## Revisit when

Anthropic answers in writing, or its terms change.
