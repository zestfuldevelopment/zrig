# Autonomous execution · approved workshop decisions

The v26 prototype tests interactions and example outcomes. This record covers the wider production design. Items beyond the working paths in README.md remain engineering work. Numerical thresholds are starting values for measurement.

## Task and control model · 1–26

The harness owns state transitions, authority checks, resource accounting, recovery, verification and intervention. The model chooses an approach and can request completion. One globally addressable task can span attempts, turns and context windows. Natural-language entry uses the established isolation rules. Structured assignments carry objective, required checks, deliverables, dependencies, deadline, profile, authority, containment, routing, recovery, escalation and budget. Inherit project defaults without a planning inference. An agent may add checks or reduce its own authority. Weakening mandatory checks and increasing authority require a designated owner.

Standard is the default. Supervised increases review frequency. Autonomous favours bounded remediation and escalation by exception. Custom exposes individual controls. Profile, containment and spending authority are independent. Record live changes and their provenance.

Support Queued, Running, Verifying, Recovering, Waiting, Blocked, Paused, Completed, Partial, Failed and Stopped. Record causes separately. Model silence alone establishes no terminal state. Continue only when outstanding mandatory work warrants it. Reconcile interrupted operations before replay. Suspend durably, release resources, and wake on dependencies or authorised decisions. Preserve explicit handoff references. Scheduling belongs to the coordinator.

## Allocation and routing · 27–65

Use a shared accounting library with optional coordination and local standalone use. Intersect organisation, provider account, project, agent, session, task, child and operation ceilings. Track money, uncached and total input, output, combined tokens, model and premium requests, active time, deadlines, tools, retries, verification and child consumption. The first applicable hard constraint binds. Record failed billable calls and actual cache pricing. Reserve before dispatch and reconcile actual usage. Treat uncertain costs conservatively. Shared owners grant bounded allocations. Disconnection permits use only of existing valid capacity. Central reassignment must prevent duplicate claims.

Track subscription capacity, unit, source, freshness, reset and confidence separately from API invoices and equivalent estimates. Unknown stays unknown. Preserve role and interactive reserves. Choose suitable local, subscription or approved API routes by workload. Prefer expiring capacity for useful queued work. Never manufacture demand or silently enable paid fallback. Observe privacy and model constraints through fallback and resume. Share availability across hosts.

Use historical ranges and confidence where available. At 70% review remaining work, at 85% reduce discretionary work, at 95% prioritise checks and safe handoff. At 100% admit no further unallocated expense. Keep mandatory checks funded. Give the model a compact budget signal at start, material changes or on request. Preserve stable prompt prefixes. Seek a cheaper viable plan before costly work. Additional capacity requires an authorised owner, a quantified request and evidence. Generate the final state deterministically even at zero remaining capacity.

## Efficiency and watchdog · 66–88

Prefer relevant context, valid cache, metadata, structural zexplore queries, targeted excerpts, selected files and finally broad exploration. Bound tool output and retain advertised retrieval paths. Reduce deterministically before inference. Reuse unchanged active-context content only if still available after compaction. Cross-task caches require compatible inputs, environment, policy, permissions and freshness. Share generated material only with explicit validation and provenance. Separate human and machine presentations. Measure against defensible baselines.

Normalise operation, input state and result. Detect unchanged failures, repeated exploration, oscillation, repeated denials, planning without execution, context churn, recursive delegation, duplicate assignments, excessive output, retry storms, redundant verification and stalls. Begin with three unchanged failures, three repeated reads, two equivalent denials, three ineffective remediations or three provider failures. Legitimate changed inputs reset relevant counters. Record, inform, constrain, recover, then suspend. Allow one bounded advisor or stronger route where justified. Preserve incidents and spend in F9. An agent cannot reset its own watchdog without progress.

## Intervention · 89–101

Resolve from instructions, evidence, safe alternatives, bounded recovery and authorised specialists before routing to the nearest competent owner. Never bypass a denial. Group requests only when scope remains clear. Include decision, reason, spend, requested authority, alternatives, recommendation, evidence and cost of delay. Support authorised responses through host, coordinator and mobile surfaces. Expire on time or material scope changes. Rejection suppresses equivalent requests. Timeout suspends affected work and can reroute once under policy. Independent work may continue. Measure intervention counts, latency and blocked time.

## Acceptance and resilience · 102–134

Support required, advisory and informational contracts for commands, static analysis, behaviour, artifacts, regressions, independent review, applicable proof obligations, trusted CI and human sign-off. Evaluate continuously and at completion under normal containment. Bind each result to inputs, environment and check definitions. Compare against baseline failures. Record flaky retries and modified or removed checks. Selectively invalidate on change. Show exactly what a verification summary establishes.

Use risk-based independent review, preferably a suitable distinct model. Supply objectives, criteria, baseline, changes and evidence, withholding builder conclusions initially for adversarial review. Default to read-only with separate authority for tests. Record severity, location, supporting evidence, confidence and action. Resolve disagreements through deterministic evidence, bounded rebuttal and adjudication. Start with two review repair cycles. Multiple reviewers are opt-in for high-risk work.

Apply bounded backoff with jitter, provider instructions and shared outage information. Reconcile tool timeouts, interrupted effects and crashes. Respect context isolation, policy and nested recovery budgets. Authorise isolated alternatives and unambiguous owned restoration. Preserve evidence of abandoned attempts. Prevent silent reversal of external effects.

## Coordination, interface and measurement · 135–182

Local subagents and independent hosted agents share assignment semantics. Bound recursive delegation by depth, concurrency, authority and budget. Support authorised redistribution, stable assignment IDs, leases and priority-aware scheduling. Consume evidence directly. Emit deterministic notifications for state changes, exceptions and subscriptions. An idle lead needs no polling inference. The host owns fleet views.

F6 reports usage, F9 presents evidence, F10 controls the current task. Keep existing permanent keys. Adapt labels to width. Use boxed panels, existing intervention surfaces, compact cost and activity, explicit pause at a safe boundary and separate stop. Surface harness corrections distinctly. Respect precedence and locking for task-type defaults, CLI overrides and policy export. The shared prototype covers all 27 scenarios listed in src/execution.js.

Measure total expenditure divided by verified successful outcomes, including failures, delegation, retries and checks. If no outcome qualifies, the ratio is undefined. Track autonomous completion, human attention, regressions, recovery, interrupted resumes, duplicate work, uncached context, retrieval efficiency, model success by workload, confirmed review findings per dollar, resolution time, verified latency and containment gaps. Keep measurement local by default. External reporting is opt-in. Require sufficient evidence and uncertainty estimates before recommending routing changes. Adaptive routing requires explicit enablement.

## Invariants for production tests

1. Delegation cannot increase authority.
2. Chargeable work requires an authorised reservation.
3. Required containment cannot silently disappear.
4. Consequential operations produce required evidence.
5. Completion claims cannot replace required checks.
6. Ambiguous ownership blocks destructive restoration.
7. Waiting triggers no unnecessary inference.
8. An agent cannot authorise its own increase.
9. Shared capacity cannot be spent twice.
10. Executing agents cannot silently rewrite required history.

Evaluate suitable state transitions and accounting properties for formal verification. No formal proof or production security guarantee is supplied by the simulator.
