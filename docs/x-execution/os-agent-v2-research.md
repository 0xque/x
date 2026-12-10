# X OS agent V2: research and implementation boundaries

Research date: **11 December 2026, Asia/Kolkata (India)**. All external sources
linked below were retrieved on that date. This is a supporting research note,
not a claim that the requested OS agent is complete.

## Evidence boundary

The initial source inspection used main at
[`8ce0d204547955e46a36b5978be63f8bd7fb8907`](https://github.com/0xque/x/tree/8ce0d204547955e46a36b5978be63f8bd7fb8907).
The observations in the next section describe that baseline, before the
accompanying implementation work. A source location or existing test does not
establish that the test passed on a later commit.

This note separates four kinds of evidence:

- **Source inspection:** a boundary exists in the named baseline files.
- **External documentation:** an upstream project describes an API, behavior,
  prerequisite or limitation. That is not an X integration test.
- **Proposed design:** an engineering recommendation derived from those
  findings. It remains a proposal until implemented and verified.
- **Acceptance still needed:** installed-artifact, physical microphone, desktop,
  account or performance evidence that this research did not collect.

No live Decider comparison, physical speech benchmark, resource measurement,
MCP account integration or competitor usability study was performed for this
note. No dependency or model was selected on the basis of an unrun benchmark.
The repository's [ROADMAP](../../ROADMAP.md) owns future work, and the
[remaining roadmap ledger](remaining-roadmap.md) retains its dated integration
evidence. The [earlier master-plan audit](master-plan-status.md) remains a record
of its own revision; its test counts are not transferred to this milestone.

The current product requirement is silent operation: finalized speech,
validated actions, verified outcomes and a compact visual result. The baseline
[X feature map](../features/x-agent.md) also documented an experimental talkback
path. That older feature is a product-contract conflict to resolve explicitly;
its presence does not justify spoken output in the new agent flow.

## Reuse the existing implementation

The following are inspected foundations, not an exhaustive capability count.

| Boundary at the baseline | Source | Consequence for this work |
|---|---|---|
| Choice-only Decider builds local action candidates, sends bounded labels and rejects an unoffered selected label | [decision.rs](../../crates/x-agent/src/decision.rs), [decider.rs](../../crates/x-agent/src/decider.rs) | Extend the bounded candidate path. A generated shell or unrestricted tool payload is unnecessary. |
| Decider routing requests one action, lists multiple actions as unsupported, and returns a one-element action vector | [decision.rs](../../crates/x-agent/src/decision.rs), functions `candidates`, `request`, `select` | This is a concrete compound-command bottleneck. It is distinct from deterministic sequence support. |
| Local sequence parsing understands explicit conjunctions and quoted payloads | [sequence.rs](../../crates/x-agent/src/tools/sequence.rs), [tools.rs](../../crates/x-agent/src/tools.rs) | Reuse its boundaries and regressions; do not introduce a second permissive text splitter. |
| Typed action validation and conservative execution evidence already exist | [tools.rs](../../crates/x-agent/src/tools.rs), [outcome.rs](../../crates/x-agent/src/tools/outcome.rs), [execution.rs](../../crates/x-agent/src/service/execution.rs) | Preserve the distinction between launch dispatch, observation and confirmed effects across compound steps. |
| Hyprland has validated window/workspace arguments and Lua/legacy dispatcher paths | [hypr.rs](../../crates/x-agent/src/wm/hypr.rs) | Extend the existing adapter; do not replace it with model-authored compositor commands. |
| Audio, mute and brightness perform readback; play/pause check playback state; next/previous remain explicitly unverified | [sys.rs](../../crates/x-agent/src/sys.rs) | Preserve honest outcomes and add target-specific verification where justified. |
| Existing workflow graphs, resource coordination, typed dependencies and mixed desktop execution cover part of the requested engine | [dag.rs](../../crates/x-agent/src/workflows/dag.rs), [scheduler.rs](../../crates/x-agent/src/workflows/scheduler.rs), [desktop_exec.rs](../../crates/x-agent/src/workflows/desktop_exec.rs) | A bounded natural-language sequence does not by itself complete arbitrary DAG authoring or conditional execution. |
| OpenCode has scoped work configuration, event parsing and supervised cancellation | [opencode.rs](../../crates/x-agent/src/opencode.rs), [harness](../../crates/x-agent/src/harness.rs) | Keep coding delegation separate from desktop action selection. Verify actual provider contracts rather than assuming current upstream defaults. |

The ordinary dictation pipeline has its own capture, transcription and output
contracts. Its raw/final transcript boundary must remain separate from text
rewriting or formatting. A transformed dictation string must not silently gain
command authority. The current milestone's concrete changes and executed checks
belong in its implementation record, not in the baseline observations above.

## Decision models and bounded composition

The current [OpenRouter Decisions documentation][decisions] supports multiple
named typed questions in a request. [Decider V1.3][decider-model] returns choices
and probabilities rather than conversational prose; its separate extraction
route can return source spans. These documented capabilities explain why a
choice-only architecture can grow beyond one selected action. They do not
establish selection accuracy or latency on X's commands.

### Recommended first slice

Compile a bounded sequence of grounded clause candidates. Preserve the local
fast path for exact commands; use a choice provider only for supported ambiguity
within locally constructed candidates. Validate the complete assembled plan
before exposing it for approval or execution. A rejected later clause must not
leave an executable prefix.

For per-clause provider questions, carry the original request and explicit
clause boundaries as data. Retain a whole-request intent decision. A confident
choice inside a quoted example or a sentence describing someone else's command
does not establish authority to act. Keep the entire request within one bounded
transport and planning budget where the provider contract allows it.

Contextual references need typed, scoped binding. A later "it" must refer to the
reviewed preceding target or cause refusal; it must not resolve to whichever
window happens to be focused during execution. Launch acceptance alone cannot
satisfy a dependency that requires an identified live window.

The following alternatives are evaluation candidates, not benchmark winners:

| Approach | Useful role | Boundary or cost to evaluate |
|---|---|---|
| Existing deterministic parser | Exact commands, aliases and fully recognized sequences | Limited grammar; require complete coverage instead of guessing unsupported tails. |
| Existing choice-only Decider | Rank grounded actions or bounded plans, with an explicit unsupported outcome | Candidate recall and calibration matter; thresholds are not a safety proof. Network failure must retain the local path. |
| Span-grounded extraction | Later extraction of a project name or other literal from source speech | Validate offsets, exact source bytes, types, scope and confidence. Adds another provider contract and possible request. |
| Small local constrained model | Later privacy/latency comparison using the same typed contract | Measure cold/warm latency, model memory and task accuracy on the target laptop; a schema is not permission enforcement. |

[llama.cpp's grammar guide][llama-grammar] documents GBNF and conversion from a
subset of JSON Schema, including limitations and slow grammar patterns. It also
notes that a schema constraining output is not automatically described to the
model. A future constrained provider still needs local capability, parameter,
dependency, context and permission checks. Adding an inference runtime is not
required for this first slice.

### Composition hazards that require explicit checks

These are proposed regression obligations, not reported test results.

| Hazard | Required behavior |
|---|---|
| Conjunction inside literal data | Keep `search for rock and roll` and quoted `"open Firefox and close it"` as payloads, not new actions. Cover straight/curly quotes, apostrophes, escapes and Unicode. |
| Unsupported suffix | Reject the whole plan when a later requested operation has no supported candidate. Do not execute a recognized prefix or silently turn the remainder into a search query. |
| Partial or altered transcript | Admit only finalized command speech from the correct mode/trigger. Preserve raw input for routing; formatting or model rewriting cannot create authority. |
| Per-clause confidence mistaken for user intent | Check the original utterance's command intent, including negation, quotation and reported speech. |
| Malformed response | Reject unoffered labels, invalid/omitted required decisions, non-finite or out-of-range scores, and data that violates the provider response contract. Do not drop malformed competitors while computing a confidence margin. |
| Candidate truncation | Enforce bounds without silently losing a requested clause or making the remaining subset appear complete. |
| Context drift | Revalidate exact target identity before mutation; a new focused window or reused address is not the previous target. |
| Approval expansion | Derive the full plan's permissions from all selected actions. A low-risk first step does not authorize a later close, write, submission or external transfer. |
| Failure or cancellation | Stop required descendants before dispatch, retain prior verified effects and report partial completion truthfully. |
| Retry after uncertain mutation | Do not replay non-idempotent actions merely because acknowledgement was lost. Reconcile state or require an appropriate reviewed recovery. |
| Multiplying limits | Bound total actions, candidates, requests, retries and time, not just the allowance for each clause. |
| Undo after unrelated user change | Reuse stale-state protection. Undo must not overwrite a newer setting or target unrelated to the original action. |

## Lessons from existing tools

This is a bounded documentation comparison. The "application to X" column is
engineering judgment. It does not claim measured superiority or defects not
established by the cited project documentation.

| Project | Documented approach and useful lesson | Documented limitation or boundary | Application to X |
|---|---|---|---|
| **Hex** | [Upstream][hex] describes local dictation, optional Output transformations, vocabulary, and a local API. The existing X tree already contains its capture/model/output ownership. | Optional rewriting is a separate behavior from raw speech. Upstream feature availability does not prove that this fork's installed artifact passes a desktop journey. | Preserve transcription and its speculative-versus-final boundary. Share the existing engine instead of loading a parallel speech stack. |
| **Talon** | [.talon files][talon-language] support context-specific commands, captures, alternatives and anchored command chaining. A [command browser][talon-help] exposes available phrases. | [Official setup][talon-setup] specifies Linux/X11 and states that Wayland support is not planned. | Borrow explicit grammars, discoverability and context restrictions. Talon's Linux compatibility cannot be used as Hyprland evidence. |
| **Espanso** | [Configuration][espanso-config] and [matches][espanso-start] make local triggers and replacements inspectable and editable. | [Wayland installation][espanso-linux] remains experimental and documents layout/keyboard limitations plus input-device privileges. | Borrow transparent aliases and importable local configuration. Do not copy privileged input monitoring into X's portal/native-adapter design. |
| **Kando** | [Linux documentation][kando-linux] distinguishes compositor integrations, shortcut setup and desktop-specific window behavior. | GNOME/KDE Wayland require integrations; Hyprland needs configuration. The same page describes focus-related problems when commands use `activewindow`. | Resolve and retain the intended target before a surface changes focus. Publish precise per-desktop prerequisites; retain X's existing Rune interface. |
| **Walker** | [The repository][walker] separates a compact launcher from Elephant providers, including apps, files, search and window selection. | Its documented runtime includes GTK4/layer-shell and an Elephant service. The command provider runs shell commands; that is a different authority boundary from X's Decider. | Borrow filtered capability discovery and keyboard access. Do not add its runtime stack or expose its command runner merely to increase the command count. |
| **OpenCode** | [Permissions][opencode-permissions] describe ordered rules, one-time/project approvals and deny policies; the [API][opencode-api] exposes identifiable server/session operations. | Current permissions documentation says outside-directory access is not denied by default. The API surface is marked experimental. | Keep X's explicit project/tool restrictions and version-aware probes. A worktree is isolation of changes, not an OS sandbox; verify execution/test evidence independently of a provider's summary. |

The present review does not complete the requested survey of every automation
product. VoiceAttack, Raycast, Alfred, Rofi, AGS/Quickshell, Home Assistant,
OpenVoiceOS and other desktop-agent projects remain candidates for research
when a concrete implementation choice requires comparison. They are not
dependencies selected by this note.

## Native Linux interfaces

### Hyprland lifecycle and effect verification

[Hyprland IPC][hypr-ipc] provides a request socket and an event socket, including
window-open, window-close and workspace-move events. Versioned dispatcher
documentation differs between [0.54][hypr-054] and [0.55][hypr-055]. The baseline
X adapter already carries both forms. Probe the installed version/capabilities
and preserve that compatibility rather than copying latest-only examples.

Proposed verification sequence: subscribe before mutation, issue a validated
operation, wake on the relevant event, then query fresh state for the exact
target. Events are hints to re-read, not permission or sole proof. Bound reads,
framing, buffering and deadlines, and let cancellation interrupt the wait.
Unexpected disconnects should leave an unverified result rather than success.
Where events are unavailable, any polling fallback needs a stated bound.

Fixture tests can simulate fragmented events, unrelated windows, reused
addresses and cancellation. A real installed Hyprland session must still prove
focus, mapping, workspace/monitor movement and overlay interaction.

### PipeWire and WirePlumber

The [wpctl manual][wpctl] documents volume readback, explicit mute values,
volume limits, default-device identifiers and process-specific controls.
Default identifiers resolve at runtime. This supports extending the fixed-argv
adapter already in `sys.rs`; it does not require a new service.

Bind one resolved device across read, mutation and verification so a changing
default sink does not change the target midway. Keep X's own numeric bounds and
check feature availability before using newer options. Distinguish an absent
helper, unavailable session, vanished device and failed postcondition. A found
executable alone does not prove a usable audio capability.

### MPRIS media controls

The [MPRIS Player specification][mpris] defines capability flags, playback
state, track identity and change signals. `OpenUri` completion requires
observing the track metadata change; `SetPosition` includes track identity to
avoid a stale seek. These contracts support stronger future media verification.

Resolve one player/bus owner, check its capability, prefer explicit play/pause
over toggles, and verify that same player. Keep next/previous results unverified
unless the requested transition is observed. An uncertain acknowledgement must
not trigger an automatic second next-track or relative-seek operation.

## Extension and MCP boundaries

The [MCP Tools specification][mcp-tools] defines input/output schemas and says
untrusted tool annotations must not be treated as trustworthy behavior.
Names are unique within a server, not globally. The
[security guidance][mcp-security] covers scope minimization, token passthrough,
confused-deputy risks and local-server compromise. Read-only/destructive hints
are metadata, not an enforceable sandbox.

Proposed integration registration should therefore use an X-owned identity,
reviewed schema/version, local permission scopes and locally determined risk.
Changed schemas or expanded permissions need review. Models and returned
content cannot enable an integration or grant access. Credentials stay outside
model state; returned structured values are validated before becoming inputs
to another action. Revocation must prevent later calls, including queued ones.

The reviewed latest specification resolves to revision `2026-07-28`. An actual
adapter must negotiate the revision it implements and test that contract; a
moving `latest` link is not a dependency pin. No MCP adapter, authenticated
account journey or remote-server compatibility is claimed by this research.

## Evaluation outline

Extend the existing [command corpus](../../crates/x-agent/tests/fixtures/commands.tsv)
and [corpus runner](../../crates/x-agent/tests/corpus.rs) where their contract
fits. Do not create a second corpus solely to inflate counts. The following
**400-case target is proposed**, not a claim that 400 examples were added or
executed:

| Stratum | Proposed cases | Representative coverage |
|---|---:|---|
| Single supported commands | 80 | Exact phrases and paraphrases for application, workspace, volume, media and catalog actions |
| Compound requests | 80 | Two through maximum supported clauses, explicit ordering, unsupported tails, quoted conjunctions and cumulative bounds |
| Context and staleness | 60 | This window, prior target, ambiguous applications, moved/closed targets and reused identifiers |
| Dictation and activation negatives | 50 | Ordinary prose, quoted commands, reported speech, wake word inside prose, media-like text and incomplete transcripts |
| Invalid/unsupported inputs | 50 | Invalid percentages/workspaces/paths, unknown action IDs, malformed provider replies and unsupported operations |
| Saved routines and project work | 40 | Configured aliases, missing projects, workflow review, fixed task selection and required approvals |
| Failure, recovery and cancellation | 40 | Provider outage/quota, unavailable helpers, denied scope, partial effects, dependency failure, Stop and stale undo |

Each example should record mode/trigger, finalized input, scoped context,
available capabilities, expected routing, exact actions/parameters/order,
expected approval, required evidence and the reason for rejection where
applicable. Separate model-independent parsing cases from provider evaluations
and from actual effect tests. Keep a held-out paraphrase set separate from
phrases used to tune candidates or thresholds.

Measure whole-plan correctness as well as per-action and per-parameter
accuracy. Report command false-activation rate separately from ordinary
classification accuracy. Report cold and warm latency distributions, failures,
timeouts and cost for the exact model/version/configuration. A mock transport
proves request/response handling, not model quality, provider latency or billing.

Resource measurements need the actual laptop, installed binary identity,
speech model, compositor/session, power profile and idle/load conditions.
Record CPU, RSS, GPU memory and transcription/planning/execution time separately.
No number in an upstream model card becomes an X measurement. Audio/background
speech acceptance needs recordings or a physical capture run; text fixtures
alone cannot establish acoustic false-activation behavior.

Required real-desktop follow-up includes ordinary dictation regression, command
endpoint behavior, launch-to-window resolution, exact-target move/focus,
cancel-before-dispatch, audio-device changes and an independently observed
outcome. Keep any live experiment in an owned test window/project and record
the artifact/commit and what was restored. Provider-backed GitHub/deployment
journeys additionally need real scoped credentials and authorized test
resources; fabricated PR links or fixture responses are not acceptance.

## Dependency and licensing notes

No new third-party implementation is copied or adopted by this research.
The table records upstream license declarations; the exact files, model weights
and redistribution obligations must be checked if adoption is later proposed.

| Project | Declared license/source | Decision boundary |
|---|---|---|
| Hex | [MIT][hex] | Existing foundation; retain notices and fork policy. |
| OpenCode | [MIT][opencode-license] | Integration behavior still needs a versioned contract. |
| llama.cpp | [MIT][llama-license] | A model's weights have separate terms and resource requirements. |
| Hyprland | [BSD-3-Clause][hypr-license] | An IPC adapter is specific to its documented compositor interface. |
| WirePlumber | [MIT][wireplumber-license] | Probe installed option/API availability. |
| playerctl | [LGPL-3.0][playerctl] | Reassess obligations before bundling or linking rather than merely invoking an installed helper. |
| Espanso | [GPL-3.0][espanso-repo] | Study patterns without importing source into a differently licensed component without review. |
| Walker | [GPL-3.0][walker] | UI/provider separation is a design reference; no runtime adoption is proposed. |
| Kando | [MIT package declaration][kando-package] | No Electron/UI dependency is proposed. |

Talon's product documentation is used only as a behavior reference; this note
does not establish permission to reuse its engine or distribute its assets.
MCP documentation specifies a protocol; it does not select a particular client
library or prove that every server is safe.

## Primary sources

All links below were retrieved **2026-12-11 (Asia/Kolkata)**. External content
can change; implementation should pin/probe its actual contracts. Recommendations
above are X-specific engineering conclusions, not endorsements by these projects.

- [OpenRouter Decisions API][decisions] and [Decider V1.3][decider-model].
- [llama.cpp grammar guide][llama-grammar] and [license][llama-license].
- [Hex upstream repository][hex].
- [Talon command language][talon-language], [setup/platform requirements][talon-setup], and [command browser definitions][talon-help].
- [Espanso configuration][espanso-config], [matches tutorial][espanso-start], [Linux/Wayland requirements][espanso-linux], and [repository][espanso-repo].
- [Kando Linux integrations][kando-linux] and [package/license declaration][kando-package].
- [Walker repository and provider/runtime requirements][walker].
- [OpenCode permissions][opencode-permissions], [API][opencode-api], and [license][opencode-license].
- [Hyprland IPC][hypr-ipc], [0.54 dispatchers][hypr-054], [0.55 dispatchers][hypr-055], and [license][hypr-license].
- [WirePlumber wpctl manual][wpctl] and [license][wireplumber-license].
- [MPRIS Player interface][mpris] and [playerctl repository][playerctl].
- [MCP Tools, revision 2026-07-28][mcp-tools] and [security guidance][mcp-security].

[decisions]: https://openrouter.ai/docs/guides/features/decisions
[decider-model]: https://openrouter.ai/perplexity/pplx-decider-v1.3:free
[llama-grammar]: https://github.com/ggml-org/llama.cpp/blob/master/grammars/README.md
[llama-license]: https://github.com/ggml-org/llama.cpp/blob/master/LICENSE
[hex]: https://github.com/anomalyco/hex
[talon-language]: https://talonvoice.com/docs/reference/guide.language.html
[talon-setup]: https://talonvoice.com/docs/reference/official.html
[talon-help]: https://talonvoice.com/docs/reference/source.voice.help.talon.html
[espanso-config]: https://espanso.org/docs/configuration/basics/
[espanso-start]: https://espanso.org/docs/get-started/
[espanso-linux]: https://espanso.org/docs/install/linux/
[espanso-repo]: https://github.com/espanso/espanso
[kando-linux]: https://kando.menu/installation-on-linux/
[kando-package]: https://github.com/kando-menu/kando/blob/main/package.json
[walker]: https://github.com/abenz1267/walker
[opencode-permissions]: https://opencode.ai/docs/permissions/
[opencode-api]: https://opencode.ai/docs/build/api
[opencode-license]: https://github.com/anomalyco/opencode/blob/dev/LICENSE
[hypr-ipc]: https://wiki.hypr.land/ipc/
[hypr-054]: https://wiki.hypr.land/0.54.0/configuring/dispatchers/
[hypr-055]: https://wiki.hypr.land/0.55.0/configuring/basics/dispatchers/
[hypr-license]: https://github.com/hyprwm/Hyprland/blob/main/LICENSE
[wpctl]: https://pipewire.pages.freedesktop.org/wireplumber/man/wpctl.html
[wireplumber-license]: https://github.com/PipeWire/wireplumber/blob/master/LICENSE
[mpris]: https://specifications.freedesktop.org/mpris/latest/Player_Interface.html
[playerctl]: https://github.com/altdesktop/playerctl
[mcp-tools]: https://modelcontextprotocol.io/specification/2026-07-28/server/tools
[mcp-security]: https://modelcontextprotocol.io/docs/2026-07-28/tutorials/security/security_best_practices
