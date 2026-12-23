# Codex sign-in

Decided 2026-12-22 by the project owner.

## Decision

- M1 goes ahead on the user's own signed-in Codex, with zrig as a free, local, open-source tool.
- zrig's Codex support is for local, open-source use. It isn't offered for commercial or hosted use. zrig's own licence doesn't change OpenAI's terms, so anyone who builds on zrig has to check them.
- zrig launches the user's own Codex. It never starts a login or handles tokens.

## Reason

OpenAI's App Server page, read 2026-12-22, says App Server authentication "has never been permitted for commercial or hosted services". It lets existing local or open-source applications continue and does not say whether new ones may start. Whether zrig may is **unconfirmed**. The quotes and open questions are in [the Codex notes](../providers/codex.md#openais-terms).

## Rejected

- **Using Sign in with ChatGPT now.** zrig would handle user tokens itself, which adds security work and could delay M1. It was also understood to need a waitlist. OpenAI's [page for open-source and locally hosted apps](https://developers.openai.com/siwc/token-sharing-open-source), read 2026-12-22 and showing no date, instead describes registering at first sign-in, and sends paid or remotely hosted apps to an interest form. [Another OpenAI page](https://developers.openai.com/siwc/request-client-id) says the sign-in is "currently offered to a select group of commercial partners", so whether zrig qualifies is **unconfirmed**. Sign in with ChatGPT is also the route OpenAI names for commercial use, so it is what a later review would look at.
- **Holding live Codex work until OpenAI clarifies.** Lowest risk, but M1 would wait or another provider would have to go first.

## Revisit when

OpenAI answers, its terms change, or someone plans to bundle, sell or host zrig with Codex support. A comparison with Sign in with ChatGPT is also due before M1.
