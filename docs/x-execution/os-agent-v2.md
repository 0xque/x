# X: voice-controlled OS agent implementation

Working specification: **11 December 2026, Asia/Kolkata**. This record implements
the owner's latest request to extend the actual X repository through tested,
reviewable changes. It is the continuation entry point for that request; older
dated audits retain their original evidence.

## Product and source boundary

X is an input method: finalized speech → typed plan → permission checks →
execution → verification → a small visual result. The intended product has no
chat interface, spoken answers or artificial personality. Ordinary dictation
must remain ordinary dictation. Auto mode requires an explicit configured
command trigger. Local transcription remains the foundation.

The initial repository baseline is
[`8ce0d204547955e46a36b5978be63f8bd7fb8907`](https://github.com/0xque/x/commit/8ce0d204547955e46a36b5978be63f8bd7fb8907)
on `0xque/x:main`. The old `0xQuerencia/x` name in some inherited documents is
historical; the connected repository metadata identifies `0xque/x` as canonical.
The open PRs at the start were #237, #248 and #249: a dated Linux measurement
record and two landing-hostname changes. None is a prerequisite for the source
changes here. The laptop checkout is older than this baseline and is preserved;
native validation uses an isolated worktree.

This is a substantial existing application, not a blank project. Reuse its
typed actions, native adapters, workflow graph, scoped grants, cancellation,
provider isolation, native Rune UI and final-transcript ownership. Keep model,
dependency and UI migrations separate unless a verified incompatibility makes
them necessary. The pinned dependencies are retained for this focused agent
milestone, rather than combining it with an unrelated upstream Rune migration.

The complete requested product is **not finished**. The stacked registry
milestone now centralizes metadata for the currently executable Action set and
retires the optional Gemini talkback surface. General natural-language DAG
construction, GitHub writes, broader file/productivity controls, live model
evaluation and installed-desktop acceptance remain work.

## Documentation map

Use the existing repository structure instead of maintaining eight duplicate
top-level descriptions:

| Requested deliverable | Authoritative location for this work |
|---|---|
| Research | [OS agent research](os-agent-v2-research.md), with primary sources and unmeasured comparisons labeled |
| Architecture | The architecture section below, the [feature index](../features/README.md), and the linked source |
| Implementation ledger | The milestone ledger below and the PR's actual commit/check links |
| Capabilities | crates/x-agent/src/capabilities.rs is the executable Action metadata source; CLI and Quick discovery are generated from it |
| Design | [Existing native design system](../design-system.md), with the silent-product constraints below |
| Security | The execution boundaries below, [grants](../../crates/x-agent/src/grants.rs), and exact action validation |
| Testing | The reproducible checks and evidence section below; physical acceptance remains separate |
| Roadmap | [ROADMAP.md](../../ROADMAP.md) links here; prior package IDs remain in the [earlier ledger](remaining-roadmap.md) |

## Current implementation audit

These classifications describe inspected implementation, not a supported-platform
certificate. The baseline core suite actually ran: 745 library tests and one
corpus test passed; 16 tests across all targets were ignored. The passing corpus
contains 255 lines including comments and at least 200 negative dictation cases.
It is a deterministic parser corpus, not measured model accuracy.

| Area | Baseline classification and actual source | Remaining gap |
|---|---|---|
| Local transcription and dictation | Implemented, insufficient physical verification for this revision: `src/transcription`, `src/linux/dictation.rs`, `src/dictation` | Real microphone, endpoint, language, accuracy and latency acceptance on the owner's machine |
| Dictate / Actions / Work / Auto / Smart | Implemented, with a broken Linux authority boundary: `src/agent_host.rs`, `src/linux/dictation.rs` | Route original final speech before optional transformations; pin the mode at capture |
| Wake words and hands-free capture | Implemented with unsafe partial-completion behavior: `src/agent_host/wake.rs` | Duration limits and stream interruptions must discard partial commands; noise recovery must remain explicit |
| Typed Actions | Registry milestone: `tools::Action` delegates risk/permissions to `capabilities.rs`; descriptors cover the current executable variants | Broader roadmap operations still need real implementations before they may appear as available capabilities |
| Choice-only Decider | Partial: `decision.rs`, `decider.rs` | Baseline selects one action and explicitly rejects multiple actions; compound grounding and full-plan choices are needed |
| Deterministic compound commands | Implemented: `tools::plan_rules`, `tools/sequence.rs` | Five ordered actions, supported grammar and literal rules; not arbitrary conditional planning |
| Foreground Actions execution | Implemented with a broken compound-target boundary: `service/planning.rs`, `service/execution.rs` | Baseline binds native window identity only for standalone requests |
| Permissions and evidence | Implemented and tested core boundaries: `grants.rs`, `service/policy.rs`, `tools/outcome.rs` | Every added capability still needs exact scope, policy, cancellation and verification coverage |
| Native windows/workspaces | Implemented but platform acceptance incomplete: `wm`, including Hyprland/Sway/X11/KWin adapters | Broader monitor, geometry and layout commands; target-specific live acceptance |
| Audio, brightness and media | Partial: `sys.rs` | Eight operation variants; readbacks exist for volume/mute/brightness/play-pause, while track transitions remain unverified |
| Browser | Partial: `browser_tab.rs`, `computer.rs`, `desktop` | Some tab actions dispatch keys; bounded accessibility execution exists; not every requested browser operation has native proof |
| Context and voice editing | Implemented but insufficient live verification: `context`, `edit`, native context bridges | Broader file/project/recent-result references, browser state and target-field acceptance |
| Projects and developer work | Implemented foundation: `projects`, `harness`, `worktrees`, `service` | Configured project tasks and end-to-end coding-provider acceptance, not unrestricted shell |
| Workflow engine | Implemented and core-tested: `workflows/dag.rs`, `scheduler.rs`, `desktop_exec.rs` | Natural-language graph composition, richer output bindings and requested productivity nodes |
| GitHub | Partial: `github_read.rs` | Read-only PR inspection exists; reviewed branch/commit/push/PR/CI-log/release workflows are not complete |
| Quick command UI and help | Implemented but incomplete: `quick`, native Rune panes | Help embeds documentation excerpts rather than a single generated capability registry |
| Background work and approvals | Implemented: service/harness activity, native work and review panes | Installed-provider progress and recovery acceptance; polished compact execution overlay |
| Broad files/productivity/MCP | Missing or partial relative to the new request | Scoped file mutation, scheduling, timers/notes/calendar, reviewed extension registration and connectors |
| Silent product contract | Talkback command/Labs setting removed in the stacked registry milestone | Review default notification audio and finish compact visual execution feedback |

No count of 200–250 working capabilities is claimed. Count registered,
implemented, permissioned operations with verification support when the registry
exists; examples and aliases must not inflate that count.

## Architecture and execution boundaries

### Input and routing

Audio capture owns the recording boundary. Local transcription may produce
speculative text for an indicator, but only a completed recording and final
transcript can enter action routing. Record the chosen mode when capture starts.
A later setting change must not reinterpret already captured dictation as an
instruction. A command recorded under a now-revoked or changed mode must fail
without being pasted into another application.

Resolve Agent intent from original final speech. Corrections, replacements,
OpenCode rewrites and user transformations belong to the dictation output path;
they cannot manufacture a wake word or authorize an action. Explicit raw
dictation and printed captures remain dictation. A printed capture used by
X's dedicated recorder still must reject incomplete audio before returning text.

### Planning

The deterministic parser remains first. For supported language outside its
grammar, the Decider selects among locally constructed complete plans. Every
candidate uses existing typed actions and validated literal parameters. Keep the
existing bounded choice protocol and whole-utterance intent check; model output
is a label, never shell, code, a new action schema or permission.

The first compound slice is deliberately bounded: at most five actions and
twelve candidate plans. Validate every clause and the whole sequence before
offering or returning a plan. Unsupported tails, malformed response scores,
unknown choices, unresolved targets and excessive ambiguity must not leave an
executable prefix. Literal search and typed text retain explicit quote rules.

The next planner milestone should compile supported dependencies into the
existing workflow DAG. Reuse typed `Existing` / `FromNode` identities and proof
edges. Do not infer that an application has a window because its launcher
returned, or bind "it" to whichever window gains focus later. Conditional
branches and result-reference types need their own validation and tests.

### Permission, execution and verification

Derive permissions and risk from every selected action. Approval covers exact
scope, targets and operation, not a model's description. Background speech,
webpage text, provider responses and extension annotations cannot grant
authority. Preserve explicit approval for close/typing/external transfers and
the existing stricter Computer and Work policies.

Prepare exact existing native-window targets before presenting a compound
Actions task. Revalidate identity, expiry and context at dispatch. Refuse a
dependency the foreground executor cannot prove; the saved-workflow path may
already provide the stronger binding. Missing or ambiguous later targets reject
planning before any earlier action starts.

Execution evidence is typed: dispatch accepted, observed state, confirmed
postcondition, unverified effect, failure or cancellation. A completed phase is
not automatically confirmed success. Failed or unverified required work stops
dependent dispatch. Reuse existing resource locks, scoped cancellation, bounded
process ownership and stale-state-aware undo. Do not automatically retry
non-idempotent actions after uncertain delivery.

### Native integration and UI

Extend native interfaces already present: compositor IPC, accessibility,
D-Bus/MPRIS, existing WirePlumber/PipeWire helpers, portals and XDG discovery.
Probe actual availability and versions. Do not advertise KDE, GNOME, macOS or
Windows acceptance based on Linux fixture tests.

Keep Rune and the current compact monochrome identity. The intended UI consists
of a small execution indicator/checklist, searchable generated command catalog,
existing workflow/editor/review surfaces, history, preferences and integration
permissions. No chat bubbles, speech synthesis, generic AI dashboard or decorative
animation is needed. Native layout changes require the existing golden and
accessibility checks; capture or routing fixes should not cause UI churn.

## Milestone ledger

Branch: `feat/x-voice-agent-foundation-20261211`. The initial foundation in this
milestone was committed as
[`7b3f7018283a18fb5bd51bf410784a6b9a8968d6`](https://github.com/0xque/x/commit/7b3f7018283a18fb5bd51bf410784a6b9a8968d6)
and published for review in [PR #250](https://github.com/0xque/x/pull/250).
These references apply to V2-002 through V2-006. The published Git tree was
verified against the tested local index (`b313634a2ec63bdeac7af8704a4a79d9280ced95`).
The PR was open at the time of this initial implementation entry.

This ledger records completed local checks and links ongoing native/hosted
validation to the exact implementation revision. The PR's verification section
and [checks](https://github.com/0xque/x/pull/250/checks) carry final run outcomes;
a running check is not a pass. Documentation-only follow-up commits do not
change the implementation revision identified above. Subsequent source fixes
are separately committed on the same PR and verified at their exact revision.

The browser-destination follow-up reproduces and fixes a new compound-planner
regression: `please open Chrome then search YouTube for cats` must search in
Chrome. Both planners now reuse the existing adjacent-browser/search folding
helper. Explicit browser overrides, intervening actions and non-browser apps
remain unchanged. This preserves a browser destination, not a native window
identity. The added regression failed with the wrong selected plan before the
fix and passed afterward; its aggregate results are recorded below.

| ID | Feature | Status | Dependencies / implementation | Tests and evidence | Commit / PR / blocker |
|---|---|---|---|---|---|
| V2-001 | Repository/source audit and reproducible baseline | Baseline executed | Current `main`, open PR inspection, immutable baseline checkout | Locked core suite: 746 passed total, 16 ignored | Baseline `8ce0d204`; no physical acceptance inferred |
| V2-002 | Original final-transcript routing and captured mode | Implemented; integration checks pending | `src/linux/dictation.rs`, `src/linux/dictation/routing.rs` | Original-text, transformation, mode-change and raw/printed boundaries | Native Hex check requires system libraries absent from scratch; validating on native host |
| V2-003 | Reject truncated hands-free commands and recover explicitly | Implemented; independently reviewed | `src/agent_host/wake.rs`, `wake/segmenter.rs` | Sustained speech, limit/discontinuity discard, drain and recovery regressions | Exact final native tests pending |
| V2-004 | Bind all compound native-window targets | Implemented; aggregate core suite passed | `service/planning.rs`, existing native controller | Eight new real Service/Controller regressions with fixture backend: ordering, close approval, identity reuse, expiry, model origin and no partial prefix | Physical compositor acceptance remains open |
| V2-005 | Complete bounded Decider choices | Implemented; aggregate core suite passed | Existing typed Actions, quote-aware boundaries, choice provider | 28 Decider tests, including 16 new injected-provider, browser destination, literal, malformed-response, Unicode and bounds regressions | No live provider accuracy/latency measurement yet |
| V2-006 | Research, architecture and remaining-work traceability | Implemented | This record, research note, feature map and existing roadmap | Source/primary-link inspection; no benchmark winner asserted | Supporting deliverable in implementation PR |
| V2-007 | Exact commit, remote branch, PR and CI reconciliation | Commit and PR published; local core gates passed | V2-002 through V2-006 | Published tree matches tested source; hosted and native changed-code checks attached to PR #250 | Final native/hosted outcomes are reported in the PR; no merge or release |
| V2-008 | Authoritative typed capability registry and generated discovery | Implemented on stacked branch; publication evidence recorded after gates | capabilities.rs, tools::Action policy delegation, Decider labels, service request metadata, workflow validation, Quick and CLI catalog | Registry drift/example tests plus full core/native compile gates | Stacked on PR #250; no unimplemented operation is added merely for catalog count |
| V2-009 | Silent agent surface | Implemented on same stacked branch; publication evidence recorded after gates | Gemini talkback CLI implementation, Labs toggle and native row removed | Full Hex compile/CLI parse coverage; dictation feedback remains separate | Audio-notification default review remains part of native UI milestone |
| V2-010 | Dependency-aware spoken desktop DAG | Implemented on stacked branch; publication evidence recorded after gates | service/spoken_graph.rs, existing graph scheduler, desktop_exec::Target::FromNode | Deterministic + Decider graph compilation, exact launch-output binding, ambiguous-launch failure propagation, no foreground fallback | First dependency slice covers launch/focus/move, numbered workspaces and ordered registered browser/system steps; project/task/files/conditions continue in later slices |
| V2-011 | Scoped recent-file dependency | Implemented on next stacked branch; publication evidence recorded after gates | recent_files.rs, files.find_recent, files.open_recent, graph-only FindRecentFile/OpenFoundFile, exact FileKey binding | Exact parser + remote-planner denial, ambiguity/symlink/executable/stale-file regressions, service voice journey, full core/native gates | “Downloaded yesterday” currently means exactly one ordinary PDF below Downloads whose filesystem modification date is yesterday in the machine local timezone; contents are never read and browser download provenance is not claimed |
| V2-012 | Owner-configured project task registry | Implemented on next stacked branch; execution intentionally not yet enabled | project_tasks.rs, registered project stable IDs, argv-only task presets, loopback readiness, owner task CLI controls | Registry persistence/security tests plus native CLI parser and full core/native gates | Task definitions reject shells, executable paths and non-loopback readiness; Decider/model cannot author argv. Supervised process execution is the next slice |
| V2-013 | Supervised configured project task execution | Published in stacked PR #255 from implementation commit `531c252894fa928e9d8bb06a394f2a26e913a93e` | project_processes.rs, DAG ProjectTask job, project_task_exec.rs, dedicated queue/start grants, project resource serialization | Real loopback server readiness, metadata/executable revalidation, cancellation-during-readiness process-group reap, service start/stop voice journey, scheduler serialization | Linux-only kernel TCP peer ownership and shared unreaped-leader process-group cleanup; other platforms are unavailable until equivalent proof exists. |
| V2-014 | Verified project readiness → browser handoff | Published in stacked PR #255 from implementation commit `531c252894fa928e9d8bb06a394f2a26e913a93e` | internal browser.open_loopback, graph-only OpenProjectTaskEndpoint, shared typed Started output, exact live-process recheck | Real start→ready→browser service journey, stale/foreign output refusal, per-instance identity, fresh kernel TCP peer and HTTP proof at dispatch, strict loopback parser and remote-planner construction denial | Only explicit HTTP 127.0.0.1/::1 endpoints with ports; public URL policy remains unchanged; browser rendering is not claimed |
| V2-015 | Reviewed GitHub pull-request publication | Implemented and merged in [#256](https://github.com/0xque/x/pull/256) | `github_publish.rs`, `github_publish/transport.rs`, `service/publication.rs` | Tested-artifact approval, stale identity, isolated HTTPS transport, exact remote readback, Stop and one-shot failure regressions | Tested head `60364718f690b88e258d5a4a9256d100b274853b`, merge `b45f84eb0d21d2adaaecbe82cfa337786f8a812c`. Live fixture publication still pending. |
| V2-016 | Exact-head hosted CI inspection | Implemented and merged in [#257](https://github.com/0xque/x/pull/257) | `github_read.rs`, `developer.github.inspect_ci`, native `github-ci` CLI | Exact identity refusal, conservative check classification and remote-planner denial | Tested head `cf0a19f2d752746b940ddb7cafd757f2ac9748a9`, merge `1500383c7cd76bcadf020d38e2e3aa031d5592d9`. CI metadata is a point-in-time observation. |
| V2-017 | Reviewed spoken coding-to-PR journey | Implemented and merged in [#258](https://github.com/0xque/x/pull/258) | `service/developer_journey.rs`, `project_tasks.rs`, existing artifact DAG and separate review from V2-015 | Real Git and Cargo artifact fixture with fake provider/publisher, separate approvals, stale configuration, Stop and failed test cases | Tested head `d9c6e50bd3604f5ec3adac8aa8974ca249620f64`, merge `184cf4e23f1995c0549ca1d5b6844e386a17f6a6`. Installed voice, live provider and real publication are unverified. |
| V2-018 | CI readback within the spoken developer journey | Implemented and merged in [#259](https://github.com/0xque/x/pull/259) | V2-015–017, `github_read.rs`, `service/publication.rs` | Spoken service entry point with real Git/Cargo fixtures covers the second approval, exact published identity, pending checks, stale head and Stop. The reader requests only identity and check metadata. | Tested head `eec9819fd822375a2fb7fbedf9fefe3c36ad61ee`, merge `20dc8461725bb28b96a77fda458d8e4473cb9d5c`. Full live spoken publication still pending. |
| V2-019 | Local Decider comparison and separate fixture acceptance | Implemented and merged in [#260](https://github.com/0xque/x/pull/260) | `decision/benchmark.rs`, `examples/decider_fixtures.rs`, `scripts/decider-bench.py`, `scripts/decider-fixture-acceptance.py` | Fixed synthetic transcripts and application catalog, shared typed shortlist and DAG projection, readback through inert desktop fixtures | Cloud: 836 library tests and one corpus test passed. Rules and MiniLM passed the separate eligible fixture gate. Tested head `c96c9295be480846cd4a175a07490d44cebdb44f`, merge `200b80b5fe3c52e072f5bcdad27857a51d30c85e`. [CPU pilot and native instructions](decider-local-evaluation.md). Laptop, installed voice and Kev runtime acceptance remain pending. |
| V2-020 | Verified window unmaximize | Implemented and merged in [#261](https://github.com/0xque/x/pull/261) | `wm/mod.rs`, `wm/targets.rs`, `service/planning.rs` and `window.unmaximize` | Exact identity and readback, stale undo and no-op fixtures. 838 library tests and one corpus test passed locally. | Tested head `55fe9e75b08ce27b01549ab5912536a23c7768a8`, merge `e51ce59d6737666c0510390c3a41c7b29f79420e`. Hosted Sway readback passed. Installed Hyprland acceptance remains pending. |
| V2-021 | Restore the code-shape gate | Implemented and merged in [#262](https://github.com/0xque/x/pull/262) | `tools/rules.rs` from V2-019 and `src/control/cli/snippets.rs` | Existing code-shape gate passed. Isolated snippet command fixture verified stdin, JSON listing, confirmation and owner-only storage. | Initial native Compile found a missing agent-CLI trait import. The explicit import passed the fresh hosted checks. Tested head `bd7c10a258925ababfafa7b9d741a6d0fdd73d49`, merge `94370ec357b664cd6e108bff8caf823b8562c7fc`. |
| V2-022 | Read-only Linux battery status | Implemented and merged in [#263](https://github.com/0xque/x/pull/263) | `sys/battery.rs`, `sys.rs` and `system.battery_status` route through the existing typed system executor | Fixtures cover multiple batteries, absent batteries, malformed values, peripheral scope and bounded reads. | Tested head `e454006971a99b01fe4ccd04013c38afeb217c1a`, merge `be2aeeb0ba066bb267e98fea5915736f09dd2374`. Physical laptop battery acceptance pending. [Linux kernel power supply class](https://docs.kernel.org/power/power_supply_class.html) |
| V2-023 | Exact named download discovery | Implemented and merged in [#264](https://github.com/0xque/x/pull/264) | `recent_files.rs`, typed local planner, bounded reviewed desktop graph and `files.find_named_download` | Spoken service fixture checks explicit review and name/size output. File fixtures check ambiguity, symlinks, executables and scope. Malformed and compound requests bypass the remote planner. | Tested head `0fbdac43d969c77de7405f248e6e6656efc603dc`, merge `e7c51c2b081b841a5f8801045e28608aa2ed9a36`. The final head handles the internal step in Rune's read-only editor. Broader authorized roots and file modification operations remain pending. |
| V2-024 | Conservative CI check aggregation | Implemented and merged in [#265](https://github.com/0xque/x/pull/265) | `github_read.rs` following V2-016 and V2-018 | A check set made up solely of skipped or neutral results is incomplete. At least one real success is required for passing. | Tested head `f245d06aac4054fdc7aa8edbb27be6ec4894c234`, merge `3cb4c663ed2d85fa8322d9e353f3ecbaa58f237d`. Exact-head read remains point in time. |
| V2-025 | Restore embedded X Quick help in Nix packaging | Implemented and merged in [#266](https://github.com/0xque/x/pull/266) | `nix/package.nix` includes the four documents already embedded by `quick/help.rs` | The older source projection reproduced all four missing-file compile errors. The corrected projection compiled and passed both Quick help tests. | [Full Linux run at the battery head](https://github.com/0xque/x/actions/runs/48783216950) exposed the inherited filter failure. The corrected [full Linux run](https://github.com/0xque/x/actions/runs/48785338359) passed. Tested head `b9a2e577e6657f52cb298a901a957b0b3d697513`, merge `d2149a33befe64fd0031d4562c4a7b3749e28366`. |
| V2-026 | Verified window fullscreen and exit | Implemented and merged in [#268](https://github.com/0xque/x/pull/268) | `window.fullscreen`, `window.exit_fullscreen`, the exact-window controller and native adapters | 847 x-agent library tests and one corpus test passed locally. The spoken service fixture covers ambiguity and explicit review. Headless Sway and X11/Openbox verified entry, exit and undo on their owned windows. | Tested head `392c9dfa683c3a267871d4ff7b73c9d178de3dbf`, merge `e33ff2cdc520f0a31a315ab6581857240c898dbe`. [Compile](https://github.com/0xque/x/actions/runs/48790026542) and [unsigned macOS arm64 preview](https://github.com/0xque/x/actions/runs/48790026541) passed. Standalone i3 execution and installed desktop acceptance remain unverified. |
| V2-027 | Verified workspace return and stale undo refusal | Implemented and merged in [#271](https://github.com/0xque/x/pull/271) | `workspace.return`, verified switch history, Sway/i3 and X11 workspace observation | 852 local x-agent library tests and one corpus test passed. Headless Sway and X11/Openbox verified return and undo on isolated desktops. Fixtures cover expiry, stale workspace, unsupported capability and failed readback. | Tested head `4c45302df85f68ac16e687dbe8a08d64fd61c016`, merge `ac8af52f6f61c031a162a9fceb1b0fb7fd15f06c`. [Compile](https://github.com/0xque/x/actions/runs/48793560334) and [unsigned macOS arm64 preview](https://github.com/0xque/x/actions/runs/48793560413) passed. Standalone i3 and installed desktop acceptance remain unverified. |
| V2-028 | Verified exact-window floating and tiling | Implemented and merged in [#272](https://github.com/0xque/x/pull/272) | `window.float`, `window.tile`, exact-window review and Sway compositor readback | 857 local x-agent library tests and one corpus test passed. Headless Sway verified both modes on the same owned window and workspace. The initial smoke exposed that the adapter skipped Sway's floating node type. Fixtures cover that type, stale mode and workspace, Stop, mandatory review and unsupported adapters. | Tested head `007efe4240552a2dad195375bcdfc9eea9c5764a`, merge `3f346661a63bbb4428e9362a6dff364b78275eb9`. [Compile](https://github.com/0xque/x/actions/runs/48795453596) and [unsigned macOS arm64 preview](https://github.com/0xque/x/actions/runs/48795453498) passed. Sway controls the resulting placement. Installed desktop acceptance remains open. |
| V2-029 | Verified Sway floating-window geometry | Implemented and merged in [#274](https://github.com/0xque/x/pull/274) | `window.center`, `window.resize` and the reviewed native window controller | 862 local x-agent library tests and one corpus test passed. Headless Sway verified both actions and exact rectangle undo on its owned terminal. The spoken-service fixture confirms manual approval and protects the reviewed target when focus changes. | Tested head `a96ba1a07f6ca3cc355d4ec0e4edae2571d8bc38`, merge `a02b391341085bb0648cf5d63220e1d1046915f7`. [Compile](https://github.com/0xque/x/actions/runs/48868995503) and [unsigned macOS arm64 preview](https://github.com/0xque/x/actions/runs/48868995509) passed. Installed Sway and laptop input acceptance remain open. |
| V2-030 | Owner-local named timers | Implemented and merged in [#276](https://github.com/0xque/x/pull/276) | `timer.start`, `timer.list`, `timer.cancel`, the Actions service and the native expiry watcher | 869 local x-agent library tests and one corpus test passed. Fixtures exercise individually approved Actions, exact cancellation, duplicate names, deadline expiry across service restart, lock contention, private storage and local-only routing. | Tested head `7052ba1af3949abf4ee48ecbee8b5a0c0ec6e92f`, merge `f7448c9ca5def5341948ce8c97656c149601a682`. [Compile](https://github.com/0xque/x/actions/runs/48873110617) and [unsigned macOS arm64 preview](https://github.com/0xque/x/actions/runs/48873110274) passed. Installed application, desktop popup delivery and physical input acceptance remain open. |
| V2-031 | Durable owner-local timer inbox | Implemented and merged in [#278](https://github.com/0xque/x/pull/278) | `timer.inbox`, `timer.mark_seen`, local CLI inbox and unseen status count | 871 local x-agent library tests and one corpus test passed. Fixtures cover actual expiry during a pending review, restart, stale and late receipts, bounded retention and legacy files. Hosted Linux exercised the CLI parser, wire action and review output. | Tested head `1f21e43262d44090e144c1f4b26102d19ba01af2`, merge `e703da9a8b7cd79e4c91fa5e435cca29ba50575b`. [Compile](https://github.com/0xque/x/actions/runs/48876366924) and [unsigned macOS arm64 preview](https://github.com/0xque/x/actions/runs/48876367006) passed. Installed desktop notification delivery and physical input remain open. |
| V2-032 | Reviewed local one-shot reminders | Implemented and merged in [#280](https://github.com/0xque/x/pull/280) | `reminder.schedule`, `reminder.reschedule`, `reminder.cancel`, `reminder.list`, `reminder.inbox`, `reminder.mark_seen` and local CLI | 875 local x-agent library tests and one corpus test passed. Fixtures exercise actual expiry across restart, fixed offsets, stale reschedule/cancellation, late arrival, and routing privacy. Hosted Linux also runs the two inbox CLI regressions. | Tested head `84ec579256b848a7d7856a13eff751362728c975`, merge `622e609a519fe4220a5072a91ad890919242db12`. [Compile](https://github.com/0xque/x/actions/runs/48879980726) and [unsigned macOS arm64 preview](https://github.com/0xque/x/actions/runs/48879980778) passed. Installed desktop and physical input acceptance remain open. |
| V2-033 | Snooze one reviewed due reminder | Implemented and merged in [#281](https://github.com/0xque/x/pull/281) | `reminder.snooze` and the existing owner-local receipt store | 877 local x-agent library tests and one corpus test passed. Fixtures exercise same-ID rescheduling from the due inbox, repeat expiry after restart, stale acknowledgement, ambiguous names and a newly scheduled same-name item. | Tested head `627abad76418c0f013a75814b16eecf3c1fb333c`, merge `b2a9a75c23f1d14e0e690faa635a9599f5ee9cf4`. [Compile](https://github.com/0xque/x/actions/runs/48880331602) and [unsigned macOS arm64 preview](https://github.com/0xque/x/actions/runs/48880331596) passed. Installed desktop and physical input acceptance remain open. |
| V2-034 | Reviewed read-only local document checks | Implemented and merged in [#283](https://github.com/0xque/x/pull/283) | `files.list_documents`, `files.checksum_document`, `files.verify_document`, `files.compare_documents`, and the Linux descriptor adapter | 883 local x-agent library tests and one corpus test passed. Spoken Actions fixtures use known digests, same-size replacements and two exact synthetic scopes. Linux fixtures exercise multi-chunk reads, unsupported entries, cancellation and limits. | Tested head `25781e7dd711d519116fc4ec653a58255074b11c`, merge `c1b1c6140f9ded9f1ffcbbac18521508c5741153`. [Compile](https://github.com/0xque/x/actions/runs/48884379637) and [unsigned macOS arm64 preview](https://github.com/0xque/x/actions/runs/48884379609) passed. Byte checks require Linux, and installed desktop and microphone acceptance remain open. |
| V2-035 | Reviewed metadata comparison between two document folders | Implemented and merged in [#284](https://github.com/0xque/x/pull/284) | `files.compare_document_folders` and the bounded inventory adapter | 886 local x-agent library tests and one corpus test passed. Spoken Actions fixtures exercise missing names, changed sizes, equal sizes with different bytes, and a replaced scope. A Linux fixture rechecks metadata and the entry budget. | Tested head `23ed23cd3128b9536d681d6c018a091b626048c4`, merge `8848fdfadeab0ac25a4767e7ddb3063e027f9329`. [Compile](https://github.com/0xque/x/actions/runs/48884783858) and [unsigned macOS arm64 preview](https://github.com/0xque/x/actions/runs/48884782957) passed. Installed desktop and microphone acceptance remain open. |

## Reproducible checks and evidence

Baseline commands:

```sh
cargo test --locked -p x-agent --all-targets
cargo fmt --all -- --check
python3 scripts/code-shape.py --check
```

The baseline core test command passed with **745 library tests + 1 corpus test**;
**16 tests were ignored** across targets. The baseline code-shape check fails
because `src/app_settings.rs` already exceeds the 1,500-line hard ceiling. Do not
raise that ceiling or describe this inherited failure as introduced by the
current work. New modules remain small and focused.

Required changed-code checks:

```sh
cargo fmt --all -- --check
cargo clippy --locked -p x-agent --all-targets -- -D warnings
cargo test --locked -p x-agent --all-targets
cargo clippy --locked --bin hex --tests -- -D warnings
cargo test --locked --bin hex linux::dictation
cargo test --locked --bin hex agent_host::wake
git diff --check
```

After the browser-destination fix, the complete changed-core run passed
**769 library tests + 1 corpus test**, with **16 ignored tests** across targets:
770 passed total, including 24 new core regressions. The initial foundation
commit had 768 library tests + 1 corpus test passing. Core Clippy passed with
warnings denied, workspace rustfmt
passed, and `git diff --check` passed. The code-shape check was rerun with all
new files staged; its only hard failure remains the unchanged baseline
`src/app_settings.rs` ceiling. No threshold was relaxed. Full Hex changed-code
compilation and runtime-specific tests are separate gates below.

Keep baseline and changed-code build directories separate, and verify that new
test names actually execute. An early reused baseline target returned zero
matches for a new filter; that result was discarded, and a clean changed-code
target executed the new tests. Standalone helper runs import production code;
they do not establish full application integration.

Local full Hex compilation initially stopped at missing `alsa.pc`. Installing
system packages is unavailable in that scratch environment. The native CachyOS
host has ALSA, XKB, X11, OpenSSL, Clang, CMake and the shader compiler. Its
isolated worktree completed the baseline full `cargo check --locked --bin hex`
successfully in 7m17s with Rust 1.100.0. Changed-code native gates are tracked
separately. No real
microphone, focused window, clipboard or account is operated by these unit checks.

### Published revision and continuing checks

PR #250 was opened against the inspected `main` baseline with the exact source
tree used for the core gates above. The same implementation commit was fetched
and checked out detached in the isolated native worktree after a clean-state
check. Native validation uses two build jobs, debug information disabled and
lower scheduling priority. Runtime tests use a separate application-support
directory rather than installed user settings. Full native Hex Clippy,
including test code and warnings denied, passed at the initial implementation
commit in 37.78s. Later source revisions require their own incremental native
gates; those outcomes are reported with the exact commit in the PR.

The existing repository workflows started automatically for the non-draft PR:
Compile (Linux, macOS, Windows) and the macOS arm64 preview. Linux's existing
workflow includes real Sway/X11 window smoke tests; those are separate from the
fixture-backed compound tests. No workflow was changed or manually dispatched.
Use the PR checks link for the current head's run links and conclusions. The
native full-Hex Clippy and `linux::dictation` / `agent_host::wake` filter results
are recorded in the PR verification section when they complete.

Live provider accuracy, physical microphone/compositor acceptance,
CPU/RAM/GPU usage and transcription benchmarks remain unverified. Generic
foreground Type still targets current focus rather than an exact reviewed
field; this milestone's target binding applies only to native Window actions.

### Merged foundation stack (2026-12-11)

The owner authorized merge of the X OS-agent implementation. The first five
PRs were merged sequentially with ordinary merge commits and exact-head checks.
Before retargeting each next stacked PR to main, the current main tree was
confirmed identical to its previously tested parent tree. After each merge,
the resulting tree was confirmed identical to the tested PR head.

| PR | Tested implementation head | Main merge commit |
|---|---|---|
| [#250](https://github.com/0xque/x/pull/250) | bae96dd16125880b8902bc5aba3456cb166c3aba | 023fa02f31e63470d9239cf58f868548c20012d4 |
| [#251](https://github.com/0xque/x/pull/251) | f55f5e7015f3721899e5aa2ef2180969823c13b5 | b1142dc5d9b9f3c7addf5386a88f22ebf5fadb02 |
| [#252](https://github.com/0xque/x/pull/252) | 78e622b5299ae90847c512d505557e4e0bfb0505 | 9543652482b31ad6a0510f907061b6a03621cefd |
| [#253](https://github.com/0xque/x/pull/253) | 1bd6b04213dc0804858cdedd9104f844a4c053be | 594f7165bddf1cb38127a6e3066716e00997ffa3 |
| [#254](https://github.com/0xque/x/pull/254) | 6d12ed6ff69ed3bed584b9fac5ead8f370a70abe | 29e74a64c40f9bac9979334caab21556f1496172 |

Hosted Compile and macOS arm64 preview validation passed for all five
implementation heads. Preview publication was skipped by workflow policy.
Automated review did not provide substantive review findings (Copilot quota
and skipped CodeRabbit review); no review was fabricated or dismissed. No
branch protections were bypassed. No release is claimed.

### Project readiness ownership hardening (PR #255)

The original HTTP-only readiness proof was insufficient: a preexisting or
racing local listener could answer the probe while the task's process was alive.
The hardened implementation refuses occupied readiness ports, binds the
accepted reverse TCP tuple/socket inode to a descriptor in the owned Linux
process group before sending HTTP, requires a valid bounded status line and
rechecks the fresh proof under the desktop input lease. Per-start ownership
generation prevents old output from matching a recycled PID. The shared
harness guard retains the unreaped process leader through native group cleanup.
Actual server and foreign socket fixtures exercise the kernel proof. macOS and
Windows task-process execution are explicitly unavailable until native peer
ownership is implemented. Process groups are not a security sandbox.

### Reviewed publication boundary hardening (PR #256)

The initial publication implementation exposed a Windows-only strict-Clippy
regression (the test-injection setter was compiled on a platform without its
service tests). It is now restricted to the test platforms that use it.
Publication also verifies effective fetch/push routing, isolates the reviewed
object store from all project and inherited Git push configuration, uses the
fixed GitHub CLI credential helper without reading tokens, and pushes only
the reviewed commit to a generated ref at the exact HTTPS repository. The
branch is checked before and after the push. A fixed GitHub PR creation
request and independent read-back bind author, both repositories, branches,
commit, URL and number. Stop after a network write preserves observed facts
and reports possible partial publication rather than implying no write occurred.
Local fixture tests verify isolation, changed remote refusal and the one-shot
review/cancellation boundary; a real authorized fixture-repository write
remains an acceptance gate.

### Stack portability and verification updates

The shared process instance UUID is used by all platforms, including refusal
stubs. The initial Linux ownership hardening passed native tests but Windows
caught an unnecessary Unix-only import. The identical one-line fix is on
current PR heads #255 `4ccb56626a767a60d24b56e9c6c9dd54f8881031`,
#256 `60364718f690b88e258d5a4a9256d100b274853b`, and #257
`cf0a19f2d752746b940ddb7cafd757f2ac9748a9`. Exact-head hosted gates
were restarted. Before that portability fix, #255 passed 809 library tests,
#256 passed 821, and #257 passed 824, each plus the corpus test and strict
core Clippy. Final hosted results must be checked on the actual merge head.

### Hosted developer stack integration (2026-12-11)

The three merges above used ordinary GitHub merges with expected head SHAs.
Each resulting main tree matched the tested head. At each retarget the new
base preserved the previous tested predecessor tree, and the resulting
comparison merge tree matched the next head. Exact-head Compile passed on
Linux, macOS and Windows x64, including Linux Sway and X11 compositor smoke
tests. The separate macOS arm64 executable check passed and its PR publication
job skipped.

- #256 [Compile](https://github.com/0xque/x/actions/runs/48774192579) and [macOS arm64](https://github.com/0xque/x/actions/runs/48774192559)
- #257 [Compile](https://github.com/0xque/x/actions/runs/48774202938) and [macOS arm64](https://github.com/0xque/x/actions/runs/48774202745)
- #258 [Compile](https://github.com/0xque/x/actions/runs/48775729929) and [macOS arm64](https://github.com/0xque/x/actions/runs/48775729938)

The Cloud checkout independently passed workspace formatting, strict core
Clippy and 832 library tests plus the corpus test at the #258 tree.
Sixteen tests were ignored. The #258 merge tree's code-shape failures
are `crates/x-agent/src/tools.rs` and `src/control/cli.rs`; the older
`src/app_settings.rs` location no longer exceeds the non-test ceiling.

### Verified window unmaximize

The `window.unmaximize` operation uses the existing window adapters and
binding checks for spoken Actions plans. The controller verifies the native
window identity, visible state, original workspace and unmaximized state.
Undo rechecks the recorded post-state before restoring maximization.
Regression coverage includes a focus change after review, a compositor that
acknowledges without changing state and a window moved after the change. The
Sway smoke extends its real disposable window journey with unmaximize and
undo. Installed Hyprland acceptance remains pending.

### Code-shape gate recovery

V2-019 separated deterministic command rules from the action registry to take
the synthetic application catalog as an input. The offline snippet command
parser and handler now live in `src/control/cli/snippets.rs`. Together these
changes clear both remaining 1,500-line code-shape failures using the existing
thresholds.

### Verified native fullscreen

`window.fullscreen` and `window.exit_fullscreen` use the explicit Actions path
and the existing exact-window review. Native readback checks identity, known
fullscreen state and original workspace. Undo repeats those checks before
restoring the previous state. X11 keeps fullscreen independent of maximize.
The Sway/i3 adapter uses workspace fullscreen and refuses to replace another
fullscreen container, including split containers or global fullscreen.
Hyprland, KWin and Windows report these two operations as unsupported.

The hosted smoke tests exercise the typed controller with real headless Sway
and X11/Openbox. Service and adapter fixtures cover ambiguous approval, stale
identity, unsupported states and an ineffective command. Installed desktop
acceptance remains open.

### Verified workspace return

`workspace.return` uses the latest recent, verified X switch between numbered
workspaces. Return and workspace undo check that its destination is still
active before dispatch and verify the newly active number afterward. The
Sway/i3 adapter rejects duplicate workspace numbers for navigation. X11
rejects destinations outside the current desktop list. The hosted Sway and
X11/Openbox smoke tests exercise this path. Installed desktop acceptance
remains open.

### Verified window floating mode

`window.float` and `window.tile` require standalone approval and an exact
window in Sway. X rechecks identity, reviewed state and workspace, and uses
explicit native enable or disable. Readback verifies the selected window's
new mode and workspace. The other command can change the mode again. Layout
placement follows the compositor. Other adapters report these operations as
unsupported, and headless Sway coverage uses an owned fixture window.

### Verified floating-window geometry

`window.center` and `window.resize` are standalone, explicitly reviewed
Sway operations. X binds the exact visible floating window and reads its
logical-pixel rectangle, native workspace identity and usable bounds. It
checks them again before dispatch and verifies the full resulting rectangle.
Undo restores the old rectangle only while those values still match.
Other adapters report geometry unavailable.

### Local named timers

`timer.start`, `timer.list` and `timer.cancel` are standalone local Actions.
The service stores bounded deadlines and recent expiry receipts in an
owner-private registry. It binds cancellation to an exact timer ID at review,
then rechecks that the timer is still running before saving. Expiry is
tracked against the system clock and recorded before the running service
reports it. Linux desktop notifications use the existing setting and omit
timer names. The timer list remains available after restart.

`timer.inbox` reads durable elapsed receipts. `hex agent timer-inbox` can
read while a foreground task is active, and the control status exposes an
unseen count. `timer.mark_seen` requires explicit approval for an exact
cohort of receipt IDs, names and deadlines. A stale review refuses the
whole write. Receipts that elapsed after review stay unseen. Old receipts
reported through the activity feed enter the inbox as unseen. The bounded
store can reclaim seen receipts to make room for a new timer.

### Native command discovery

Quick's catalog browses the generated registry by category and ranks exact
IDs, titles and examples ahead of broader term matches. Every catalog
target is read-only. Results have stable IDs, bounded pages and a local-only
empty state. The descriptor detail shows the current availability check,
the applicable approval policy and the evidence the executor can provide.
Changing the search clears the selected detail. The operator can reopen
or refresh a descriptor to read its latest availability.

[#286](https://github.com/0xque/x/pull/286) merged at
`340b6374da79693ff46293c83a98c4215cb2debe`. The
[exact Linux run](https://github.com/0xque/x/actions/runs/48966786373)
passed the keyboard-and-pointer parity case, all four catalog/review
goldens, and the installed Nix check. The fixture verifies that browsing
the catalog never creates an action task. [#287](https://github.com/0xque/x/pull/287)
made unsigned preview publication separately opt-in. Host keyboard and
physical input acceptance remain open.

### Owner-local Markdown notes

`notes.create`, `notes.append`, `notes.read`, `notes.list` and `notes.rename`
are direct, reviewed Actions. The app-owned notebook preserves quoted Markdown and
case-insensitive titles. Reads, appends and renames bind the exact note ID
and revision. Appends and renames recheck the reviewed note under the
writer lock. Atomic state write and readback establish the new revision.
Creation and rename refuse conflicting titles.

The notebook is bounded and stays in private X support storage. Note text
is available in the selected task result. The event stream receives only a
short status message, and the existing audit ledger records typed request
metadata. This slice handles notes explicitly authored inside X.

[#288](https://github.com/0xque/x/pull/288) merged at
`9e83ac028b858482d6dd70dd3d1f44e019338342`. Its
[Linux/Nix run](https://github.com/0xque/x/actions/runs/48968263965) passed.
[#289](https://github.com/0xque/x/pull/289) merged at
`f2a74a7a5266687fd995c968eb294c166682c00b`.
Its [Linux/Nix run](https://github.com/0xque/x/actions/runs/48969560202)
passed the native Rune note literal fixture and CLI coverage. Both
exact heads passed Linux/macOS/Windows Compile and unsigned macOS builds;
publication was skipped. Installed desktop and physical microphone
acceptance remain open.

### Reviewed local document checks

`files.list_documents`, `files.checksum_document`, `files.verify_document`
and `files.compare_documents` require direct, approved local Actions.
Linux can bind an exact Downloads or Documents folder, one optional child
folder, and the named ordinary files. The review holds descriptors and
rechecks the scope and identity before and after observation. Listings read
bounded metadata. Byte checks use bounded reads, report hashes or equality,
and do not include raw file contents in the result.

The Linux implementation requires kernel support for `openat2` and procfs.
It rejects symbolic links, mount crossings, hard-linked files and nonregular
or executable files. The other platform adapters report the feature
unavailable. The existing recent-file discovery and opener keep their scope.

`files.compare_document_folders` binds both reviewed scopes and compares
eligible names and byte sizes. Each bounded inventory is rechecked against
the original folder and entry metadata before the result is presented.
Use the separate byte comparison to check document contents.

### Scheduled local reminders

`reminder.schedule`, `reminder.reschedule` and `reminder.cancel` require an
explicitly approved local Actions request. Creation and rescheduling accept
an exact date and numeric UTC offset, at most 366 days ahead. Approved
mutations recheck the deadline under the lock. Rescheduling and cancellation
pin the pending reminder ID, name and deadline, and refuse a changed or
already due target.

The reminder store shares the timer store's bounds and atomic write/readback
mechanism and uses separate owner-private state and lock files. The native
lifecycle watcher records due reminders and emits a local count when X is
enabled. `reminder.list`, `reminder.inbox`, `reminder.mark_seen` and the
direct `hex agent reminder-inbox` read and acknowledge durable receipts
through the same reviewed-cohort semantics as timers. Reminder expiry stays
inside X. Installed desktop and physical input acceptance remain open.

`reminder.snooze` takes a unique unseen receipt and a future instant.
Approval moves the same ID from due to pending. The lock rechecks the
receipt and refuses a new pending reminder with the same name. A previously
reviewed acknowledgement cannot consume a snoozed receipt.

The scheduling and snooze merge commits suppress automatic preview
publication from their pushes to main. Both PR heads passed the full hosted
Compile and unsigned macOS arm64 checks before merging.

### Continuation verification (2026-12-11)

The ordinary merges of [#259](https://github.com/0xque/x/pull/259) through
[#265](https://github.com/0xque/x/pull/265) preserved their tested source trees.
Their exact published heads passed hosted Linux, macOS and Windows Compile
and the macOS arm64 executable check. The hosted Linux Compile job includes
real headless Sway and X11 control. #261's Sway test exercised the new
unmaximize and undo. In #264 the Rune editor uses the existing read-only
mapping for the new graph step.

On #266 the full hosted Linux run passed 1,572 Hex tests, a virtual-microphone
capture/inference/paste journey, native Wayland and X11 checks, strict
test-target Clippy, 843 x-agent library tests plus the corpus test, and the
installed Nix package test. The local v2 stack also passed the code-shape gate
and strict offline x-agent checks from the Nix source projection.

The generated catalog reported 41 entries on the final implementation.
The Cloud checkout had 12 needing runtime, 1 needing permission, and 28
unavailable with its current desktop and hardware. The [local Decider
evaluation](decider-local-evaluation.md) records the held-out corpus, measured
model results, inert fixture readback and exact repeat commands.

The target laptop's installed application, Hyprland, physical microphone,
battery hardware, local GPU performance, live OpenCode and authorized
runtime GitHub fixture publication still require their own acceptance.
The [installed-artifact QA checklist](../x-release-qa.md) defines the relevant
native verification steps.

## Remaining roadmap and completion gates

| Milestone | Deliverable and acceptance gate |
|---|---|
| 1. Safe input and bounded compound foundation | Raw final-transcript routing, incomplete-audio rejection, complete-plan choices and exact compound window binding are merged. Installed physical input acceptance remains open. |
| 2. Registry and discoverability | The typed registry drives CLI and Quick discovery. The registry reports runtime and platform availability separately. Expanded executable coverage remains open. |
| 3. Dependency-aware spoken plans | Verified launch-to-window, recent-file-to-open and configured task-to-loopback flows are merged. Bounded conditions and broader dependency shapes remain open. |
| 4. Native Linux operations | Verified unmaximize, ordinary fullscreen, workspace return, Sway floating, tiling, centering and resizing, and Linux battery status are merged. Broader geometry, monitor/layout, per-device audio, power and network operations, and installed Hyprland acceptance, remain open. |
| 5. Context, files and browser | Recent PDF lookup/open, exact named Downloads discovery and reviewed document checks in Downloads or Documents are merged. Reviewed file mutations, additional owner-approved roots, richer contextual references and verified browser interactions remain open. |
| 6. Developer and GitHub workflow | Supervised project tasks, verified loopback handoff, reviewed artifact publication, exact-head CI and the spoken coding-to-PR journey are merged. Live OpenCode, installed voice, authorized fixture publication and broader developer services remain open. |
| 7. Workflows and productivity | Named local timers, one-shot reminders with durable inboxes and reviewed local Markdown notes (including rename) are merged. Typed custom parameters and conditions, focus sessions, local preferences and broader note editing remain open. |
| 8. Extensions and MCP | One concrete reviewed connector, versioned schema/permission digest, credential isolation and revocation; no implicit trust of server annotations |
| 9. Silent native interface | Talkback retired in milestone 2 stack; remaining work is default audio review, compact progress/approval/error surfaces, richer catalog/workflow/integration settings, keyboard/reduced-motion/accessibility and native goldens |
| 10. Production hardening | A paired local Decider CPU evaluation, inert fixture gate and full hosted Linux/Nix package test passed. Measured target-hardware performance, physical input and a verified release candidate remain open. |

Each milestone must contain executable changes and meaningful tests. Use focused
or explicitly stacked PRs; preserve user changes and branch protections. The
examples in the owner's request are journey gates, not evidence that those
journeys already work. Keep software gaps distinct from credentials, hardware,
native-session and publication gates.
