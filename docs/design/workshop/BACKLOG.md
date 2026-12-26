# Zestful Rig workshop backlog

These are ideas for future workshops. No implementation decisions have been made.

## Secure MCP proxy for the suite

Explore a shared MCP proxy as a potential suite component. Consider how zterm might host many independent zrig sessions, how each agent's identity, permissions and audit trail would stay separate, and where zcage fits. Explore which connections could safely be pooled and which require separate processes.

## Local AI, JEV and “advisor” models

Explore local AI, JEV and “advisor” models together. Keep the terminology open. Consider which tasks belong locally, what an advisor should see, who decides when to consult one and how its context and usage should appear in zrig.

## Presentation

- Light theme
- Dedicated mobile presentation

## F9 Evidence · approved product direction after v25

The workshop exercises the operator experience. Production work remains.

- Share a versioned format and reader across zrig, zcage, zexplore, zterm and zc. Stable scoped references, permission-controlled category and payload access, deterministic queries, cursors and incremental retrieval. Keep status and summary close to 50 and 200 tokens respectively. No implicit inference for retrieval or monitoring.
- Persist append-only records outside agent authority. Redact sensitive inputs before persistence. Reference transcript bodies and make protected diagnostic capture optional. Record effective authority, temporary exceptions, delegated limits, sandbox coverage, external actions, task boundaries, compaction, routing, verification, remediation and recovery. Support tamper evidence, independent verification and optional external anchoring. Make gaps visible and support mandatory fail-closed capture.
- Evaluate project, assignment and task-type acceptance requirements independently of self-reported completion. Support non-code evidence. Track test provenance, changed inputs and stale checks. Apply risk-based independent review, bounded retries and budget-aware remediation. Preserve failed attempts.
- Attribute subscription units, direct costs, estimated equivalents, retries and child usage without double counting. Report measurable repeated work and only claim savings with defensible baselines.
- Use incremental deduplicated snapshots before mutation, at changed boundaries, before consequential actions where supported, on request and before recovery. Respect existing changes and ownership. Allow policy-bounded autonomous restoration. Require human previews for manual restores. Stop on ambiguity, preserve external effects and record restoration scope.
- Enforce global per-user storage budgets with project overrides. Start with summaries 180 days, events 30 days, output and snapshots 7 days. Preserve pinned records until release. Mark expired content explicitly. Benchmark before shipping.

## v27 · standalone lifecycle production scope

Separate execution, presentation and logical identity. Persist intents before consequential dispatch. Reconcile interrupted outcomes before retries, preserve denials and reservations, and refresh effective authority on restore. Keep pending approvals distinct from grants. Verify workspace changes with targeted retrieval. Restore only relevant context and avoid a model call for status, inspection or snapshot creation. Record effective model transitions and invalidate stale checks. Support durable transactional storage, explicit quotas, encryption where required, schema migration with rollback and safe diagnostics. Use bounded shutdown and quarantine repeated failures. No automatic process restart for ordinary interactive users.

The release gates for efficiency require live call metering, a fixed acceptance suite, empirically incremental cache writes, and fewer median turns at stable acceptance. The packaged known-patch replay and proxy charges are rehearsal data. The production suite should include representative full assignments with held-out checks. Keep test digesting deterministic. Preserve grep and medium reads. Only parallelise independent tools, honour permissions and sequence edits before tests.

Deferred to zterm and fleet design after zrig is operational: named identity administration, templates, supervisor, workers, host placement, attachment, leases, hibernation, scheduling, migration, fleet monitoring, rolling upgrades and thousand-agent scale tests.

## v28 · Accessibility validation and mobile presentation

Test VoiceOver, NVDA and Orca with real terminal hosts, including first run, approval details, focus changes and verification failures. Check ANSI remapping, transparency, high contrast system colors, IME composition, grapheme width, long text and focus at high zoom. Evaluate a fully semantic event stream for long transcripts and native accessibility APIs. Confirm that status changes stay understandable with all decoration removed.

## v29 · Mobile integration and validation

Conversation first, no bottom navigation and an always-open composer. Verify rotation, split screens, software keyboards, zoom, reduced motion and assistive technology on phones and tablets. Give secondary panels dedicated mobile controls as needed. Validate live host events, versioned decision acknowledgments, replay protection, background synchronization and per-device draft and attachment isolation. Leave fleet navigation, push delivery, reauthentication and device privacy controls to zterm.
