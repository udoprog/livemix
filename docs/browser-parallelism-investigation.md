# Browser parallelism investigation

Card `3d05b2ae`, baseline measured on revision
`67d91d4feff6ad866ecc2abde884394f18f17fd5` with Firefox 156 and
geckodriver 0.36.0. The matrix used one already-built debug frontend at
`target/e2e-dist`; no cold Trunk build was part of a measured run.

## Environment

The post-restart baseline had 16 physical / 32 logical CPUs, about 60 GiB of
RAM (53 GiB available), no cgroup CPU or memory cap, `pids.max=74165`, and no
cgroup OOM events. The e2e environment had `E2E_SCALE`, `E2E_BROWSER`,
`E2E_HEADED`, `GDK_SCALE`, and `GDK_DPI_SCALE` unset. It did inherit
`RUST_LOG=warn`; that fact was discovered after the initial matrix and is
material to the Logs test below. Baseline records are in
`/tmp/livemix-3d05b2ae/baseline.json` and
`/tmp/livemix-3d05b2ae/browser-env.json`.

`peak_sum_rss_gib` below is a sum of descendant RSS measurements. It counts
shared pages more than once and is a pressure indicator, not physical memory
use. `min_available_gib` is the system's available-memory minimum.

## Controlled cohort matrix

The measured summary is
`/tmp/livemix-3d05b2ae/matrix-summary.json`.

| Cohort | Parallel | Pass / fail | Wall seconds | Peak summed RSS GiB | Minimum available GiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| Library (36) | 1 | 36 / 0 | 82.46 | 5.87 | 47.97 |
| Library (36) | 2 | 36 / 0 | 41.58 | 11.94 | 42.79 |
| Library (36) | 4 | 36 / 0 | 24.43 | 14.78 | 41.60 |
| Library (36) | 8 | 36 / 0 | 21.48 | 19.60 | 39.69 |
| Library (36) | 16 | 36 / 0 | 18.83 | 30.50 | 34.82 |
| Recovered historical (16) | 1 | 14 / 2 | 62.73 | 3.35 | 50.56 |
| Recovered historical (16) | 2 | 15 / 1 | 34.97 | 4.67 | 50.02 |
| Recovered historical (16) | 4 | 15 / 1 | 20.85 | 8.18 | 47.93 |
| Recovered historical (16) | 8 | 14 / 2 | 15.37 | 14.68 | 44.38 |
| Recovered historical (16) | 16 | 14 / 2 | 14.95 | 19.42 | 42.23 |

The Library cohort was green at every level. Its wall time improved through
16-way execution, so this cohort provides no evidence for port, profile,
database, device, or general scheduler collisions. The harness confines each
desk to a per-process target sandbox and uses an in-memory database; ports,
profiles, downloads, and MIDI/audio devices are also isolated
(`crates/yew-e2e/src/sandbox.rs`, `crates/yew-e2e/src/run_lock.rs`).

The recovered cohort failed the Logs test at every level. The attention test
failed at 1, 8, and 16, and passed at 2 and 4. The other recovered tests
passed. These failures therefore predate and are independent of a parallel-16
resource ceiling.

## Prior local concurrency work

The three prior local changes named in the card were reviewed as scope
boundaries rather than treated as an explanation for this run.

* `69841a4e` addressed parallel build timeouts. This investigation built the
  matching debug distribution before its measured browser windows, so no cold
  build or build timeout is included in the browser-resource results.
* `4f6a5e89` scoped the e2e run lock to the build directory (now represented by
  local commit `902a66d7`). Its rationale records that profiles, downloads,
  sessions, ports, and the desk are already per-run; this matches the isolation
  inspected here. It therefore does not explain the per-browser accumulated
  history observed inside a single run.
* `31123f2a` covered Trunk cache warmup. The present measurements deliberately
  reused a prebuilt matching `target/e2e-dist`, so Trunk cache behaviour was
  held outside the measured interval and cannot account for its resource rise.

## Recovered sessions

The completed saved run
`target/e2e-sessions/20260920-172006-soft-reel-21c2.json` contains 620 passed
and 13 failed tests. It is a useful failure catalogue but does **not** record
its parallel setting, browser choice, or environment, so it cannot by itself
attribute a failure to parallelism.

Four Chrome failures all reported a 1935-pixel screenshot for a 1548-CSS-pixel
page: exactly 1.25. The two related attention failures reported a 0.8px
outline and an opacity near the animation floor. This supports a fractional
device-pixel ratio as the source of the former failures, but the saved session
does not preserve its environment. A controlled original-code run with
`E2E_SCALE=1.25` reproduced both independent failures in session
`20260920-233514-fair-meter-ea3d`:

* the learning outline was `0.8px`, while the test required literal `1px`;
* Chrome rejected a 2000-pixel screenshot / 1600-CSS-pixel page because its
  screenshot reader accepted only integer scale factors.

`crates/yew-e2e/src/driver.rs` deliberately accepts every positive `E2E_SCALE`,
so the integer-only assertion was inconsistent with the harness contract.

## Fixed failures

Commit `d818b110` makes each `Browser::reset` create a fresh tab and close the
previous document before visiting the next test's desk. The former reset only
called `goto`, leaving the preceding document in the browser's session history.
The existing process recycle remains at 20 tests; closing the predecessor
removes the observed retained-document growth between those recycles. The page
contains an unoptimised WebAssembly bundle, but the measurements do not assign
the retained memory to a particular heap object.

The same commit adds an ignored real-WebDriver regression,
`browser_tests::a_reset_discards_the_preceding_document`. It resets through two
URLs and asserts that the old tab is closed, the active handle changes, and the
fresh tab has at most its initial plus current history entry. This follows the
established WebDriver context handling used by
`in_new_context`: switch to the newly created tab, return to the old context to
close it, then make the new tab active.

The exact validation command was:

```sh
CARGO_TARGET_DIR=/home/me/.codex/worktrees/card-3d05b2ae/livemix/target \
  cargo test -p e2e --lib -- --ignored a_reset_discards_the_preceding_document
```

It passed with the candidate in
`/tmp/livemix-3d05b2ae/reset-fresh-tab-green.log`. Replacing the reset body
with the former `goto`-only body fails the changed-handle assertion
(`reset-old-goto-red.log`). Removing only `close_window` fails the sole-open-tab
assertion (`reset-leaves-old-tab-red.log`). Those two mutations separately
exercise the retained-context and disposal parts of the invariant.

The fractional-scale corrections retain the visual claims rather than rounding
away the input: screenshot coordinates continue to be converted with the
actual floating-point scale and rounded only at pixel selection; the learning
outline must have a positive visible width instead of an exact CSS text value.
The attention regression now waits specifically for the record button's exact
opacity of `1` after capture has cleared. The old test had already proved the
class and animation name changed, but sampled the presentation while it was
still at the pulse floor. Named candidate checks passed:

* `browser_tests::a_reset_discards_the_preceding_document`;
* `E2E_SCALE=1.25 attention::learning_stays_visible_until_cancelled`;
* `E2E_SCALE=1.25 chrome::a_windows_toolbar_is_the_windows_own_chrome`;
* `attention::recording_and_solo_share_a_readable_attention_cadence`.

## Shared logging boundary

The original e2e desks isolated their databases, ports, profiles, downloads,
and process sandboxes, but not their logging input. Session applications run
in the harness process, and the tracing collector's `RECENT`/`RELOAD` state is
process global. Every Logs viewer consequently observed the same rotating
2,000-line ring and filter. This is a distinct shared-state boundary: it may add unrelated
rows or change the enabled level under concurrent Logs tests, so it is recorded
rather than attributed to browser memory. Reading that updating viewer through
sequential WebDriver element handles creates a stale-reference window. The
failure output does not identify the exact call site, so the targeted change
reads one browser-side snapshot in all three Logs observer predicates without
claiming a single proven failing line. Result types are checked; no errors are
silently converted into empty lists and no general retry was added.

The first integrated run with `RUST_LOG` unset reproduced the stale error in
the editor-error jump and search-reset tests: 639 passed and two failed in
143.01 seconds, session `20260920-234918-plain-tone-7f0f`. Memory remained
stable (27.32 GiB peak summed RSS, 37.93 GiB minimum available). Commit
`47163b2e` introduced the snapshot read; both affected named tests then passed.

## Logs condition

The original named Logs test failed even at parallel 1 under inherited
`RUST_LOG=warn`. Its fixture wrote an `INFO` marker, while the log collector honours
`RUST_LOG`; the marker is consequently not collected. With `RUST_LOG` unset,
the same named test passed in session `20260920-233734-open-pedal-f0fc` in
1.93 seconds. This was a fixture dependency on terminal logging policy, not a
concurrency limit. Instance-owned fixtures now insert entries directly and
default to INFO independently of `RUST_LOG`. Production logging still uses the
tracing adapter; browser tests no longer install or observe its global collector.

## Resource conclusion

The original full 641-test, 16-way run reached the 8 GiB available-memory
guard after 23.82 seconds. The run's sampled peaks were 57.47 GiB summed
descendant RSS, 195 processes, 4783 threads and 91% CPU, with swap growth. It was
sent SIGINT: 140 passed, 14 failed, and 487 were not run in session
`20260920-232937-quick-lane-0fcc`; no test was cut short. The 14 failures were
raw-settings 5-second selectors and blank/missing `page-mix` waits at browser
history 7--12. Repeating that failure set in fresh runs at 1 and 16 passed.
However, the later interruption experiment below reproduced this class of
failure because each test desk also handled SIGINT. The 14 post-guard failures
therefore cannot establish that memory pressure caused their timeouts. The
measured memory growth before the signal remains valid.

The controlled candidate full-16 run used the same debug frontend and inherited
`RUST_LOG=warn` setting. It completed in 144.06 seconds without invoking the
memory guard: 639 passed and two Logs tests failed, with 27.21 GiB peak summed
RSS, 37.78 GiB minimum available memory, 197 processes, and 4702 threads.
Swap remained about 86 MiB. Its session is
`20260920-233934-round-note-f939`, with sampler outputs at
`/tmp/livemix-3d05b2ae/full-p16-fresh-tab.{log,json}`. The two failures were
the known filtered INFO marker and a stale-element result. The subsequent
integrated runs above isolated the shared-log problem. The memory comparison
supports closing previous browser contexts to bound memory growth; it does not
identify a specific retained allocation or prove the original timeouts were
caused by that memory.

Lowering parallelism and a blanket timeout increase are not the remediation:
they leave the retained-document growth and the independently diagnosed scale,
presentation, and inherited-log-filter conditions in place.

## Instance-owned logging

The application depends on a `logging::Log` source for its directory, level,
entries, and client-error sequence. The production adapter uses the installed
tracing collector. Each browser test session instead owns a `logging::Memory`
source, retains it across server restarts, and inserts known entries directly.
The server's log API and stored, updated, or reset levels use that same injected
source. Unit checks cover independent rings, error sequences, and levels; three
separate mutations removing load, update, or reset binding each fail the binding
regression. The production adapter still uses process-wide tracing; this change
provides an instance boundary for injected sources rather than attributing every
native tracing event to an application.

This follows the existing storage indirection: tests observe their desk's
explicit dependency, not messages another concurrently running desk or browser
driver happened to trace. All browser tests, including Logs, remain eligible
for the requested parallelism; there is no special serial execution phase.

## Interruption and the memory-guard limitation

A controlled SIGINT run exposed a separate lifecycle problem. The harness
stopped admitting tests and allowed active tests to finish, but every test
`Application` also handled Ctrl-C and shut its server down immediately. Session
`20260921-000732-near-bus-9e2c` recorded 13 passed, seven failed, and 621 not run.
This explains why the original guard-triggered failures are not independent
proof of a memory-induced failure.

Test applications now leave Ctrl-C to their hosting runner and stop through
their explicit shutdown future. The ordinary application still handles Ctrl-C.
The same real interruption check then completed 19 active tests successfully,
with zero failures and 622 not run, in session
`20260921-001012-clear-reel-811a`. The shared result was marked incomplete and
no active test was cut short. That check was made before removing the logging
phase. With instance-scoped logging and the ordinary scheduler restored, the
check passed again: 21 passed, zero failed, 620 not run, session
`20260921-002501-loud-reed-d6cc` (`scoped-interruption.log`).

## Direct operation assertions

The first full run with instance-owned logging passed 640 tests, including all
five Logs tests, in 141.13 seconds (`20260921-002529-level-bell-c488`). The remaining
failure counted native warning messages as evidence that a broken take's rebuild
had been attempted twice. Those messages are incidental diagnostics and are no
longer captured by the explicit in-memory fixture.

The test now verifies two completed failed rebuild operations in the recording's
Library history. It still asserts one client-reported error because deduplicating
that error is the logging behavior under test. Omitting the second rebuild press
made the new history assertion fail (`20260921-003256-light-strip-4984`); restoring
it passed (`20260921-003328-mild-meter-15e8`). No new storage instrumentation or
production diagnostic capture was needed.

## Final integrated validation

On `578e7993`, all **641 browser tests passed at parallelism 16** in 141.33
seconds with `RUST_LOG=warn`, Firefox 156, and the same matching debug frontend.
Session: `20260921-003342-fair-cue-7654`. All tests used the ordinary parallel scheduler.
The resource sampler recorded 27.60 GiB peak summed RSS,
37.28 GiB minimum available memory, 196 processes,
and 4697 threads. The 8 GiB guard never fired; swap-out did not
increase. Evidence: `/tmp/livemix-3d05b2ae/full-p16-scoped-final.{log,json}`.
This demonstrates a successful full run at 16 on this machine, not a universal
parallelism limit or a guarantee against all future timing failures.

The integrated backend sweep passed 1203 library tests (seven ignored), plus
12 binary tests; the harness sweep passed 54 (one real-browser test ignored in
the unit sweep). The real-browser reset regression was exercised separately,
including failing old-navigation and missing-close mutations. Five fractional
scale checks passed at `E2E_SCALE=1.25` in session
`20260921-000711-round-take-0aa4`. Source and validation details above distinguish
fixture mistakes, shared logging, retained browser documents, and signal handling
rather than assigning every historical failure to resource exhaustion.
