# Codex sign-in

Decided 2026-12-22 by the project owner.

## Decision

- M1 goes ahead on the user's own signed-in Codex, with zrig as a free, local, open-source tool.
- No paid or hosted product includes zrig's Codex support until OpenAI answers.
- zrig launches the user's own Codex. It never starts a login or handles tokens.

## Reason

OpenAI's App Server page, read 2026-12-22, says App Server authentication "has never been permitted for commercial or hosted services". It lets existing local or open-source applications continue and does not say whether new ones may start. Whether zrig may is **unconfirmed**. The quotes and open questions are in [the Codex notes](../providers/codex.md#openais-terms).

## Rejected

Other options considered are not recorded here.

## Revisit when

OpenAI answers, its terms change, or someone plans to bundle, sell or host zrig with Codex support. Any such plan needs a new decision first.
