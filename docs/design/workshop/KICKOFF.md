# zrig engineering kickoff · v30

**For rig-lead · Implementation brief · Proposed first milestone**

Build on the existing Rust session host. Prove that an agent can finish a bounded, verifiable task unattended, that two clients can inspect or intervene safely, and that we can account for every model call. Use the approved v30 workshop as the interaction reference. Keep the JavaScript simulator out of the shipping dependency graph.

## First demonstration

Give the agent a small CSV quoting repair in a disposable checkout. Pin the starting revision, a failing quoted-field test, a JSON regression test and a spending limit. Require the edit to be approved once for this exercise. Run the same task under preauthorized policy to demonstrate unattended completion.

1. Submit from the terminal. Show the task ID, observed protection and remaining budget. Queue a follow-up. Press Escape twice. The task continues and the queue survives.
2. Disconnect the phone simulator, then reconnect when the edit needs permission. Answer the same request from both clients. One decision wins and the edit runs once. Repeat with the target changed before dispatch. The obsolete grant must fail.
3. Detach the terminal while tests run. Reattach and compare the two clients with a headless status read. Inspecting status, usage or evidence must issue zero inference calls.
4. Show the original failure, the approved edit, the passing checks against the final revision, and the settled cost including retries. Return 0 only for accepted work. Repeat without criteria and return 6. Repeat with insufficient budget and return 3 before dispatch.

Use scripted events in CI for deterministic races and failures. Run a separately labeled live exercise for actual execution and metering. The existing scripted demo executes no tools. Keep it as an engineering fixture outside product onboarding.

## First work assignments

| Lead or workstream | First deliverable | Evidence for review |
|---|---|---|
| rig-lead | Map the 20 bold v30 decisions to existing requirements and owners. Resolve incompatible semantics in the verification matrix first. | Each item marked covered, change required or deferred, with a test or issue reference |
| Session | Extend zrig-proto and zrig-core only where necessary. Reuse session identity and ordered replay. Define task, attempt, action, revision and result. | Replay produces identical six status fields across clients. Duplicate and stale actions have deterministic outcomes. |
| Host | Use zrig-host and zrig-store to bind policy, approval, reservation, dispatch and outcome. Coordinate the enforcement boundary with zcage. | A denial causes zero writes. Losing required enforcement blocks dispatch. A crash after dispatch yields a reconciled or explicitly unknown effect. |
| Providers | Report observed per-call usage and gaps at the existing adapter boundary. Record model, turn, attempt, fresh input, cache reads and writes, output, price version and capacity. | Reconcile against a live provider record. Leave missing data unknown. Block hard-capped routes that cannot bound spend. |
| Terminal | Implement the narrow Pulse and Minimal path in zrig-terminal and zrig-cli. Preserve plain mode. Include queue, steer, review, stop, usage and evidence. | PTY tests plus a recording at 76 × 24 and a narrow layout. Preserve the draft and focus across reviews. |
| Mobile | Extend the current simulator client. Reconnect, review the exact operation and show the winning decision. | Stale taps cannot execute work. Unsent text and file selections stay local. |
| Reliability and build | Automate the existing demo and the new scenarios. Race two calls for the last allocation. Inject disconnects and crashes. | Locked workspace test results, machine-readable traces, versioned fixture inputs and explicit skips |
| Independent review | Check that the final result matches the evidence and that every attempt is counted once. | Reject a stale check, a failed mandatory review, a missing required audit record and a duplicate charge |

## Resolve before changing key bindings

The [current terminal contract](https://github.com/zestfuldevelopment/zrig/blob/main/docs/design/terminal.md) ties Ctrl+C to turn interruption and discusses RIG-CMD-003. Update that requirement, help, protocol expectations and PTY cases together. Keep the existing behavior on the stable path until the replacement passes.

| Operator intent | Proposed v30 behavior |
|---|---|
| Back out | Escape dismisses one layer. It never stops work or answers a request. |
| Clear input or leave | Full-screen Ctrl+C handles selection or input first. With active work it opens exit review. Closing review leaves the task intact. |
| Detach | Preserve Ctrl+Q and Ctrl+D. State explicitly that the host continues. |
| Stop task | /stop reviews the active task and its held queue. Confirm against the current task ID and revision. |
| End host | Preserve the separate existing zrig stop command and its safeguards. |
| Interrupt automation | Test process signals and plain mode separately. Preserve recoverable state and report what is still running. |

Keep request focus protection during reconnect. An answer key must never become a prompt when the other device resolves the request. Retain existing UUIDs where stable. The workshop preference for ULIDs does not justify an ID migration.

## Merge sequence and exit evidence

1. Land a failing contract test and a requirements crosswalk. Keep the existing [first demonstration](https://github.com/zestfuldevelopment/zrig/blob/main/demo/README.md) green.
2. Land host actions, policy checks, reservations, metering and evidence with deterministic fixtures. Implement client work in parallel against the same fixtures.
3. Demonstrate the scripted race, then the live repair. Record which components were simulated. If a provider hides tool effects or charges, list that gap and keep the corresponding gate open.
4. Return one review packet with commit IDs, reproduction commands, redacted trace, result JSON, before and after checks, cost reconciliation and unresolved gaps. Keep fleet management, real-phone pairing and additional provider expansion outside this first milestone.

Run the documented baseline from the Rust checkout.

```sh
cargo build --workspace --locked
cargo test --workspace --locked
cargo install --locked --path demo --root target/demo
target/demo/bin/zrig-demo first --json
```

Compare against the unpacked v30 workshop in a separate directory.

```sh
node test.cjs
node contract-test.cjs
node out/zrig.cjs run --scenario 1 --jsonl
node out/zrig.cjs run --scenario 28 --json
```

The last command intentionally exits 6. Compare semantic outcomes across implementations. Exclude fixture IDs, timestamps and invented prices from equality checks.

## Economics

Start the fixed corpus of about 20 real tasks with this repair. Report total spend across every attempt divided by distinct accepted tasks, alongside pass rate, median turns, cache writes per turn and new tokens appended. Return null for zero acceptances and flag missing costs. One repair demonstrates accounting only. Wait for the corpus baseline before claiming savings.

## Reference material

Use HANDOFF.md, commands.json, contract-test.cjs and the two players in this directory. The [Rust workspace](https://github.com/zestfuldevelopment/zrig) and [CLI manifest](https://github.com/zestfuldevelopment/zrig/blob/main/crates/zrig-cli/Cargo.toml) informed this plan. The commands above are verification instructions for the team. No Rust build or live provider run is claimed here.
