# zrig v30 design and implementation

John approved the [160 design decisions](https://github.com/zestfuldevelopment/zrig/blob/design/workshop-v30/docs/design/workshop/HANDOFF.md). GitHub is authoritative. The [tracking matrix](https://github.com/zestfuldevelopment/zrig/blob/design/workshop-v30/docs/design/workshop/MATRIX.md) records owners, requirement mappings, implementation status and test evidence. Start with the 20 bold decisions.

## First milestone

Follow the [engineering brief](https://github.com/zestfuldevelopment/zrig/blob/design/workshop-v30/docs/design/workshop/KICKOFF.md). Run one bounded CSV repair on the existing Rust host. Demonstrate unattended completion and a separate approval race across the terminal and phone simulator. Require one decision, one effect, replay after reconnect, checks against the final revision and a reconciled cost including retries. Keep live results separate from scripted fixtures.

## Architecture priorities

- One host owns session state, task identity, actions and replay. Terminal, mobile and headless clients share those contracts. Fleet management stays in zterm and zc.
- Enforce sandbox requirements independently. Bind approvals to exact effects. Reconcile uncertain writes before retrying.
- Meter each call, reserve shared budgets before dispatch and report cost per accepted task. Inspection uses zero model calls.
- Resolve RIG-CMD-003 before changing Ctrl+C. Keep stopping the task, detaching the client and shutting down the host distinct.

## Run the reference

From [the workshop directory](https://github.com/zestfuldevelopment/zrig/blob/design/workshop-v30/docs/design/workshop/README.md), open a local copy of `out/zrig.html` or run `node out/zrig.cjs`. Run `node test.cjs` and `node contract-test.cjs` to check the simulator. No production capability is implied by passing these tests.
