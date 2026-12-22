# Working on zrig

Read [the design](docs/architecture.md), [milestones](docs/milestones.md) and [verification matrix](docs/verification-matrix.md) before changing behaviour. Use Rust for host code by default. Keep standalone operation independent of sibling checkouts.

Start with a simulated session, disconnect one renderer mid-turn and replay the missing events. Check that two clients cannot approve the same request twice.

Use the RIG IDs in tests and change descriptions. Report commands actually run and limitations. Never weaken a requirement to make a check pass. Keep verification pending until evidence is available for review. Keep real credentials and private transcripts out of fixtures.
