# Efficiency replay and live measurement contract

Run `node bench/run.cjs` from the package root, then `node build.cjs` to refresh the embedded comparison. No packages, credentials or model calls are needed. The fixture set is defined in tasks.cjs. Its 20 controlled regressions touch real workshop functions for file references, attachment counts, composer behaviour, configuration, execution limits, accounting, context isolation and time display.

For each repair the runner changes source in memory, requires the targeted test to fail, replays a known patch and requires all 20 behavioural checks to pass with the original source restored. It never changes the checked-out application. Workflows use the same tasks in the same order. The final variant runs independent retrieval in one Promise.all group and sequences the edit before checking it within one tool round. A failed edit must not trigger tests against stale code. Only the runner's structured PASS/FAIL test output is reduced. Unknown formats, grep output and file excerpts are returned verbatim. The digest includes failures, counts and a relative path to the retained log.

## Reproduction

The four JSON traces under results/ are cumulative variants. Serial moves step metadata before each prompt. Frozen uses a stable system/tool prefix and appends history and step metadata. Digest adds the test-log reducer. Batched combines retrieval and edit/check actions. Each trace includes every scripted call with task ID, model identifier, call ID, turn, cache reads, cache writes, fresh uncached input, output and estimated USD. Full before/after logs accompany them. The UI reads results/summary.json at build time.

This is a deterministic workflow comparison. The runner already knows the fixes. The turn counts describe its schedule. They do not measure a model's ability to plan or repair code. The illustrative cache assumes perfect reuse of an exact previous request within a task, no reuse across tasks and writes for all other input. Thus fresh non-writing input is zero in this simulation. It estimates one unit per four UTF-8 bytes, rounded up. Rates per million proxy units are $0.20 read, $2.50 write, $2 fresh and $8 output. Neither provider minimum cache sizes nor expirations are represented. The prefix assertion checks byte stability and growth within rounding error. Real provider write volume and savings remain unmeasured.

## Scoring actual records

Run `node bench/meter.cjs < calls.json` with an array of task records for one fixed variant. The fields below are an example of the required format, not a result.

```json
[
  {"id":"task-01","accepted":true,"calls":[
    {"call":"request-001","turn":1,"model":"provider/model","cacheRead":1000,
     "cacheWrite":120,"freshInput":80,"output":50,"usd":0.001}
  ]}
]
```

Use the provider's actual incremental bill per call. Normalise overlapping reported categories into disjoint read, write and uncached fresh input before scoring. Record retries and child work once under their parent task. A turn may contain multiple calls. Count a task as accepted only if all required checks passed. Include unsuccessful attempts and rejected tasks in total expenditure. The denominator counts only accepted tasks. Zero accepted tasks yields null, not a free outcome. The scorer rejects missing measurements and duplicate task or call IDs within scope. Unknown provider fields in the TUI stay null and cannot be mistaken for measured zeros. A subscription without a known incremental price needs a separate capacity report.

For live evaluation freeze the task set, workspace revisions, models, effort and checks. Use independent attempts and comparable cache conditions. Compare acceptance first, then median turns, cost per accepted task, new input against actual writes and provider-specific cache eligibility. Retain failed runs. The replay script is not a live model adapter.
