# AI Assistant Project Instructions (livemix)

Purpose: Low-latency PipeWire-based live audio mixer with a Yew (WASM) web UI. Core crates form a layered architecture: real‑time audio engine (PipeWire protocol + mixing), shared state & persistence, websocket API, and SPA frontend.

## Architecture (Crates & Roles)
- `crates/livemix`: Main server (binary) + audio backend + web serving. Features: `bundle` (embed built web UI via `rust-embed`), `timings` (trace DSP cycle timings).
- `crates/api`: Shared wire types + endpoints via `musli_web::api::define!`; dual Binary/Text encodings; UUID newtypes (`PortUuid`, `BusUuid`, etc). Update this when adding/removing websocket endpoints or broadcast events.
- `crates/web`: Yew 0.21 CSR app. Connects over WS (`/ws`) using generated API kinds; renders mixer, routing matrix, timings, gain/mute/solo controls.
- `crates/client`: PipeWire stream + node/port abstractions, stats, low-level event mapping.
- `crates/protocol`, `pod`, `pod-macros`, `zerocopy`, `system`: Low-level PipeWire protocol / POD encoding, FFI abstractions, polling, eventfd helpers. Treat as foundational; minimize allocations & panics inside hot path.

## Runtime Data Flow
1. PipeWire callbacks drive `AudioBackend::process` (real-time): reads input port buffers, mixes into outputs, applies per-port + per-link gains/mute/solo, collects peak samples & timing stats (ring buffer of last 128 cycles).
2. Shared state (`Shared` / `SharedClient`) is mutated by websocket handler (user actions). State changes enqueue `ClientEvent`s consumed by audio backend & web broadcast loop.
3. Websocket (`/ws`) sends API requests (e.g. `UpdateState`) -> handler mutates shared state -> events broadcast back as `api::Event::*` + periodic `TimingsEvent` + sampled peaks (`SamplesBody`).
4. Config (`livemix.json`) loaded on startup, then periodically auto-saved (5s debounce) after state changes; saving done on blocking thread. Only writes when `Config.changed` was set by consumed events.

## Key Patterns & Conventions
- Serialization: `musli` with explicit Text/Binary impls; enums often tagged (`#[musli(Text, tag = "type")]`). New fields: prefer adding with `#[musli(default, skip_encoding_if = ...)]` to keep backward compatibility.
- Channel & ID Newtypes: Macros (`uuid!`, `channels!`) generate encode/decode + UI helpers; follow existing macro style when adding identifiers or channels.
- Real-time constraints: Inside `AudioBackend::process` avoid allocations (uses `bumpalo` arena per cycle) and locks; do not perform I/O or logging except guarded by feature flags. Zeroing & mixing code assumes mono F32 format; adjust `format_matches` if supporting more.
- Event propagation: When adding new shared state fields, emit appropriate `ClientEvent` variant and extend both: (a) `web.rs` broadcast aggregation & (b) frontend `main.rs` match on `api::Event` to keep UI in sync.
- Config extension: Add runtime struct field + include in `FileConfig` with stable ordering (sort before save) to keep diffs minimal; gate optional sections with defaults & `skip_encoding_if`.
- Entity identity: Once an entity might be persisted or broadcast, give it a UUID newtype (avoid plain integers beyond ephemeral UI prototypes).
- Multi-membership modeling: For N:N relations prefer explicit small fixed-capacity collections (e.g. `SmallVec`) with reverse indices for fast removal/pruning.
- Menu components: After two similar contextual menus exist, factor shared backdrop + positioning into a reusable helper before adding a third.

## Yew Frontend Coding Style
- **Callbacks**: Use `ctx.link().callback(<callback>)` instead of `Callback::from(<callback>)` when sending messages
- **Callback props**: Use lowercase names without underscores (e.g., `onclick`, `ongroupselect`)
- **Component attributes**: Use shorthand `{prop}` when local variable name matches prop name instead of `prop={prop}`
- **Helper function parameters**: Put `ctx` parameter first in helper methods
- **HTML collections**: Use `VList` directly instead of `Vec` when generating collections of `Html` elements
- **Set membership**: Use `contains` method for set membership checks instead of `get().map()`
- **Enums over sentinels**: Use explicit enums instead of sentinel values (e.g., `enum GroupSelect { None, Existing(u32), New }` instead of `Option<u32>` with `u32::MAX` sentinel)
- **Comments**: Remove all comments unless specifically requested. Never add documentation comments (`///`) or inline comments (`//`) without explicit user request

## API Design & Refactoring Patterns
- **Boolean-to-enum conversions**: When replacing boolean fields in API structs, create descriptive enums with clear variant names (e.g., `GroupAction::Assign`/`GroupAction::Unassign` instead of `assign: bool`). Use `#[musli(Text, tag = "type")]` for tagged text serialization and explicit `#[musli(Text, name = "...")]` for variant names.
- **Toggle operations**: When implementing toggle behavior in frontend (e.g., group membership), don't pass toggle state to backend. Instead, determine current state in frontend and send explicit assign/unassign action to backend. Pattern: `let action = if is_currently_assigned { Action::Remove } else { Action::Add };`
- **Compilation fixes during refactoring**: When changing API field types, compilation errors in frontend often reveal where business logic needs updating. Use these as opportunities to clarify intent rather than just fixing syntax.
- **Multi-membership data structures**: Use `HashMap<Target, HashSet<GroupId>>` for reverse lookups (what groups is X in) and `BTreeMap<GroupId, Group>` for group storage. This enables efficient membership queries and maintains deterministic iteration order.
- **Frontend state synchronization**: When backend authority controls entity lifecycle (like group pruning), frontend should only remove entities when explicitly told by backend events, not based on local state changes.

## Build / Run Workflows
- **Development checks**: Always use `cargo check --all-features` or `cargo build --all-features` to ensure all optional features compile
- **Server (with embedded UI)**: `cargo run -p livemix --features bundle` (add `--features timings` to trace DSP timings). Default bind: `localhost:8140` (override via `--bind host:port`).
- **Dev UI (hot reload)**: `trunk serve --config Trunk.toml` THEN run server on the proxy target ports expected by `Trunk.toml` (currently proxies to 127.0.0.1:3000) so start server with `--bind 127.0.0.1:3000` OR adjust `Trunk.toml` to match 8140.
- **Build UI for bundling**: Run `trunk build --config Trunk.toml` from workspace root (not from `crates/web/`) to produce `crates/web/dist/`; ensure `bundle` feature enabled so assets are embedded.
- **Testing**: Use `cargo test --test e2e` for end-to-end tests; requires web assets to be built first.
- **Example**: `cargo run -p livemix --example capture_sine` (writes WAV of captured sine input).
- **Working directory**: Always run commands from workspace root (`/home/udoprog/repo/livemix`) unless specifically targeting a subcrate.

## Adding an API Endpoint
1. Define in `crates/api/src/lib.rs` inside `api::define!` block (request / response / broadcast body types).
2. Add data structs with `Encode/Decode` derives; keep binary compatibility (additive changes + defaults).
3. Implement handler branch in `crates/livemix/src/web.rs::MyHandler::handle` matching `api::<Name>::KIND`.
4. Add corresponding `ClientEvent` variants in `crates/livemix/src/shared/client.rs` if state changes need broadcasting.
5. Update event handling in all match statements: `web.rs` (broadcast events), `audio_backend.rs` (add stub handlers), `config.rs` (persistence logic).
6. Update frontend: listen via `ws::Handle` (add listener or extend existing match in `web/src/main.rs`).
7. If state mutated: emit `ClientEvent` variant; update audio backend `update_from_client` if real-time relevant.

## Pitfalls / Gotchas
- Mismatch of proxy port (Trunk 3000 vs server default 8140) causes WS failures; align ports in dev.
- Removing a port/bus: must clean up mixing matrices (`Processor::update_from_client` already clears bits) – keep logic mirrored if adding new link types.
- Gain/mute/solo updates must propagate to both bus link matrices and port data for accurate peak sampling.
- Config save is debounced; rapid successive changes may defer write until previous save completes (`save_again` flag). Avoid introducing blocking work on main async loop.
- **ClientEvent exhaustiveness**: When adding new `ClientEvent` variants, must update ALL match statements in: `web.rs` (event broadcasting), `audio_backend.rs` (processing), and `config.rs` (persistence).
- **Working directory**: Commands like `trunk build` should be run from workspace root, not from subdirectories, to avoid losing workspace context.

## Component WebSocket Refactoring Patterns
Goal: keep websocket logic closest to the UI that initiates it to avoid prop drilling.

Minimal pattern:
- Store a `ws::Handle` via context; keep per-request `ws::Request<T>` handles.
- Message variants pair `Action` / `OnAction` plus `WebSocketError`.
- Implement `From<ws::Error>` for the message enum and forward errors through `onwebsocketerror`.
- Use `ctx.link().callback(...)` everywhere (no `Callback::from` for messages).
- Initialize request handles with `ws::Request::empty()`.

Apply this only when a component directly triggers a backend change; otherwise keep it presentational.

## Component Consolidation & Refactoring Best Practices

### File Organization Priorities (Lessons from Control Group Refactoring)
- **Keep existing files**: When consolidating functionality, evolve existing files rather than creating new ones
- **Maintain naming patterns**: Follow the project's established component naming conventions (e.g., plurals like `Buses`, `Ports`, `ControlGroups`)
- **Preserve module structure**: Keep the same import/export patterns in `components.rs`
- **Avoid parallel structures**: Don't create new files alongside existing ones when the goal is consolidation

### Component Consolidation Strategy
1. **Choose the primary file**: Pick the file that contains the most complete implementation as the consolidation target
2. **Evolve in-place**: Extend the chosen component to handle all use cases rather than creating new components
3. **Update all consumers**: Change import statements to use the evolved component
4. **Clean up completely**: Remove unused files and update module exports
5. **Follow existing patterns**: Component names should match project conventions, not describe implementation details

### E2E Testing Integration Requirements
- **Critical**: E2E tests require `wait_page` and `wait_trigger` calls to be integrated into the components being tested, not just called from test side
- **Component integration**: Components must call `crate::e2e::page` and `crate::e2e::trigger` to enable test synchronization
  - `crate::e2e::page(page_name)` - signals when a page is loaded; `wait_page` will wake up when requested page is set
  - `crate::e2e::trigger(response_name)` - signals when a websocket response is received; only wakes up a single `wait_trigger` call
- **Do not write new e2e tests** during refactoring unless you understand the specific integration requirements
- **Focus on existing tests**: Ensure `cargo test --test e2e` continues to pass rather than adding new test coverage
- **Investigation first**: If e2e testing is requested, study existing test patterns and component event emissions before attempting

### Refactoring Validation Steps (Updated)
1. `cargo check --all-features` - ensure compilation across all feature combinations
2. `trunk build --config Trunk.toml` - verify web application builds
3. `cargo test --test e2e` - ensure existing integration tests pass
4. **Skip new e2e tests** unless specifically requested and requirements understood
5. Manual verification that functionality works as expected in browser

## Control Group Implementation Patterns
Essentials (details implemented in `ControlGroups` component):
- Data model: `BTreeMap<GroupUuid, Group>` + reverse index `HashMap<Target, HashSet<GroupUuid>>` (predictable order + fast lookup).
- Backend prunes empty groups; frontend never locally removes them.
- Membership toggles decided client‑side by inspecting current membership; send explicit Assign/Unassign.
- Broadcast events drive UI; no optimistic local removal.

## WebSocket Responsibility Map (Current Implementation)
- Mix component: Issues `UpdateStateRequest` for gain/mute/solo on `Port` and `BusLink` targets.
- ControlGroups component: Handles create, assign/unassign, and remove-all control group operations (all control group websocket requests live here).
- Ports component: Handles port add/update/remove/reorder requests.
- Slider component: Pure presentational for gain/mute/solo; delegates actions upward via callbacks provided by `Mix` (no websocket logic inside `Slider`).

Keep each domain’s websocket logic isolated; when introducing a new category of requests, prefer adding or extending a single owning component instead of scattering request code across multiple components.

## ControlGroups Component Contract
- Props: `target: ControlTarget`, `onwebsocketerror: Callback<ws::Error>` (optional).
- Internal state: `open` (bool), `coordinates: Option<(i32,i32)>`, websocket handle + request handles for create/update/remove.
- Behavior: Menu toggled via click; membership toggles send assign/unassign based on current membership snapshot; menu stays open after assign/unassign, closes on RemoveAll or backdrop click.
- Output: No custom events; relies on broadcast state updates to refresh UI. All websocket errors forwarded through `onwebsocketerror`.
- Reuse: Embed `<ControlGroups target={...} />` wherever a control target UI is shown (ports, bus links, etc.).

When adding additional per-target menus, follow this encapsulation pattern: all websocket request initiation + error forwarding live inside the component; parent only supplies target identity and optional error callback.

## Viewport Menu Positioning (Implemented Pattern)
Control group menu positioning uses fixed CSS with custom properties set from the opening click event (no runtime layout measurement):

Required CSS variables set inline on menu root:
`--menu-anchor-x`, `--menu-anchor-y`, optional `--menu-offset-y`.

Example inline style string:
`--menu-anchor-x: 120px; --menu-anchor-y: 340px; --menu-offset-y: 4px;`

Core idea: clamp inside viewport using `position: fixed; transform: translate(min(var(--menu-anchor-x), calc(100vw - 100%)), min(var(--menu-anchor-y), calc(100vh - 100%)));` (see existing `.control-group-menu`). New context menus should reuse this variable contract instead of introducing JS measurements.

## When Modifying DSP Code
- Preserve zero-allocation inner loop (no Vec reallocation; reserve upfront or reuse buffers).
- Keep `TIMING_SAMPLES` ring size small; large growth impacts latency of stats updates.
- Update tests / add a quick example if changing buffer size constants (e.g. `WANTED_BUFFER_SAMPLES`).

## MIDI
livemix carries MIDI as a *signal* and reads it as *control*, and the two share
nothing but a codec.

- **A signal.** `api::Signal` is a column on `ports` and on `buses`, fixed when
  the strip is made. A MIDI port negotiates `application/control` rather than
  `audio/dsp`, has one graph port whatever its `Kind` says, and is sized in bytes
  rather than frames. The cycle merges sequences by interleaving on offset where
  audio sums; `mixer::events` is the accumulator and `mixer::notes` is what a
  route has left sounding, finished whenever a path closes (mute, unroute,
  removal) and by the panic.
- **Control.** A device in the `MidiRole::Surface` role gets a port of its own on
  the livemix node — `mixer::Ear` and `pipewire::ear` — that no strip owns and
  nothing that walks the desk can reach. One per device, because a mapping names
  the device it listens to. With `feedback` on it gets a second port the other
  way (`mixer::Mouth`).
- **The seam is the pass between cycles.** The cycle may not lock, and every
  decision about a control message needs the model, so the cycle copies into a
  provisioned buffer and `audio::control::deliver_surfaces` /
  `deliver_feedback` act on it one wakeup later, on the same thread as every
  other control-plane pass. Anything reachable only through the PipeWire loop is
  a seam no test can hold, which is why both are functions in `audio::control`
  rather than closures in the backend.
- **A control is named by `api::ControlAddress`**, which is a *value* on the wire
  and in storage, with `Display`/`FromStr` for the one place text is needed: the
  DOM's `data-control`, which is what makes the right-click menu one delegated
  handler rather than a per-control list. The browser's half is the drawing of
  one (`ControlAddressExt`); do not add a second copy of the naming.
- **Mappings and devices are keyed config rows**, not tables: they are settings
  the server reads and acts on, so they cost no migration, no endpoint and no
  `ClientEvent` variant, and every browser already watches the table.

## Peers (two livemix instances joined)
- **`crates/peer` is a protocol of its own** and shares nothing with `api` but
  the machinery for defining one. Do not add peer endpoints to `api`: the two
  answer to different readers, version differently (this one has an explicit
  handshake and `api` has none), and have different blast radii — anything on
  `/ws` is reachable by a page in a browser.
- `peer::Hello` and `peer::Greeting` are **frozen across majors**. They are how
  two builds discover that they disagree, so a build that could not read the
  other's greeting could not read the explanation either.
- The two halves are `livemix::peer::serve` (the `/peer` route) and
  `livemix::peer::link` (dialling every configured peer). A link is symmetric
  once up; only reconnection tells the ends apart. Reconnection itself is
  `musli_web`'s — what livemix adds is whether the far end *welcomed* it.
- **Failures are reported from where they happen** (`on_error`), never inferred
  by waiting: the service retries under you, so a loop waiting for the socket to
  open waits through every failure without being told one happened.
- `api::PeerState` is the one word for where a link stands, with one
  `peer_state_key` and one `.peer-state` rule. Every surface that names a peer
  draws that, or the surfaces drift and the mixer lies about where signal is
  going. A link going down **removes nothing**.
- Settings are keyed config rows like everything else: `peer` (this machine's
  key and name) and `peers[0x…]` (one per link).
- An upgraded websocket runs in a task of its own and **does not stop when the
  router does**; `web::Closing` is the guard that tells one to.

## What crosses a link (`crates/livemix/src/network/`)
- **A component the mixer reads from, not a backend it runs inside.** The mixer
  must never learn the word "peer". `network::Feed` is what a cycle reads and
  `network::Tap` is what it writes; neither carries a link, a stream or a
  sequence number across. If a bus or a plugin ever has to be told where a
  message came from, the seam has moved and that is the bug.
- **A peer is a node in the patchbay, not a strip on the desk.** Its offers are
  published as `api::GraphNode`/`api::GraphPort` into shared state, so a rule
  names one, the patchbay draws it, and a stored `graph_links` row wires it —
  every mechanism unchanged. Identifiers carry `REMOTE_BIT` (`network::remote`),
  which is a range PipeWire never enters.
- **Two wiring passes over two snapshots.** `pipewire::graph::reconcile_graph_links`
  matches rules against its own registry snapshot and asks the daemon to wire
  what it finds; `pipewire::feeds::reconcile_feeds` matches against shared state
  and takes only what `is_remote` says. A peer's port is invisible to the first
  by construction, since it is published into shared state and nowhere else.
- **An offer is one of the offering desk's own ports** (`peer::offering`), so
  nothing is wired at that end: an output is offered as something it sends, an
  input as something it accepts, turned around when the far end draws it. Only
  MIDI is offered — audio is phase 6.
- **Both ends number their own offers**, so a stream identifier means nothing
  without which end offered it. `peer::Frame::mine` says so on the wire and
  `network::Offered` is the same fact in the tables. A number is never reused
  while a link is up.
- **What is tapped is what was published**, not what the mixer produced: a
  message carried to the next cycle would otherwise go twice.
- The browser suite runs `without_audio`, so **no e2e test can assert signal
  crossing a link**. It asserts everything up to it — offers crossing and being
  drawn on both sides. The signal itself is held in `network::engine`'s tests.

## Sharing a device across a link (`crates/livemix/src/peer/sharing.rs`)
- **Sharing is not wiring.** A wire carries the events and nothing about where
  they came from; sharing carries the *device* — the events with the identity
  still on them, which is the only form a mapping can be learned against. It is
  also one-to-many where a wire is one-to-one.
- Only a `MidiRole::Surface` is shared. An instrument crossing a link is what a
  wire is for; one shared this way would arrive with an identity and nowhere to
  be.
- **The subscriber stores it and the sharer does not.** `api::Subscription` at
  `shared[<machine>][<device>]`, keyed by both because a device's number is the
  sharing machine's own. The sharer keeps a flag and no list of who took it up.
- **A subscription carries `local`** — the `MidiDeviceId` *this* desk knows the
  device by, drawn when it is taken up. That is what makes the whole feature
  small: everything downstream names a device by one of those, so nothing under
  the link learns the word "peer".
- **`api::MachineId` is the name both ends hold**, said in the greeting and
  generated once beside the peer key. `PeerId` is this machine's private name for
  a link it configured, so the answering end has none — anything stored against
  the far machine must use the machine id.
- **Exactly one machine may drive a device.** The claim is the *sharing* end's to
  grant, restated to every subscriber, and refused on that side as well: a check
  only where it is asked for is one the asker could be wrong about.
- What a device says is a `broadcast` in shared state; each link takes a copy and
  filters it against what that subscriber asked for. Nothing is carried for a
  device nobody asked for.

## The fast path (`crates/livemix/src/network/{datagram,fast}.rs`)
- **Fire and forget.** Nothing is acknowledged, retried, or acted on except by
  playing it: the moment a datagram can cause a retransmit it has the latency of
  the socket it was meant to avoid.
- **Anything that is not exactly a datagram is nothing.** A port on a network
  takes whatever is sent to it, so magic, version and length are checked before a
  field is read, and the token — issued over `/peer`, which has already checked a
  key — before it is acted on. No control ever travels this way.
- Switched on where datagrams are *received* (`api::PeerConfig::datagrams`), a
  port rather than a flag because a firewall rule wants a number that survives a
  restart.
- One exchange settles both directions (`peer::Datagrams`), because the answering
  end of a websocket cannot ask a question. Neither end sends its own address:
  each already knows where the other is.
- **The jitter buffer (`network::jitter`) sits in front of `Arriving`**, not
  inside it: a run that took the long way round arrived fine, so what the
  counters see must be the order the network would have delivered — otherwise one
  reorder is counted as a loss *and* a late arrival. Depth is in runs, zero by
  default, and only worth setting where datagrams are.
- **Audio crosses as blocks on the same path a run of MIDI takes.** The
  handover is sized for one block (`Messages::with_message`); samples are
  written and read explicitly rather than cast, because two machines need not
  agree about byte order and the ring promises no alignment.
- **An offer carries a rate, and one at a rate this desk is not running is
  refused** — a port that is not drawn, since there is no resampler on this path.
- **One block per cycle, and a block that does not fit is refused rather than
  cut**: a short block is a click, not quieter audio.
- **Drift is admitted, not corrected.** Sender ahead drops; receiver ahead is a
  `Delivery::Missed`, counted as the xrun it is. A missing block is *never*
  duplicated: repeated audio sounds like the material, and a gap sounds like the
  fault it is. `Inactive` vs `Missed` is how a starting stream is told from a
  failing one.
- **A quiet link has nothing to notice with**, so one that has said nothing
  lately sends an empty datagram, and one that hears nothing for `fast::WINDOW`
  goes back to the control socket and says so on the peer row. Never silently.

## Testing the network (`crates/livemix/src/peer/testing.rs`)
- **`Joined::start()` stands two machines up in one process with a real socket
  between them** — router, `/peer` route, websocket, greeting, key, both engines,
  and the link task with its own reconnection. Not the audio thread: what a cycle
  would write into a handover, a test writes.
- **Use it for anything with ordering in it.** Every other test here hands one
  end's output to the other end's input by calling a function, which cannot get
  an order wrong. Both bugs this harness found were of that kind, and one of them
  meant no signal had ever crossed a real link.
- Read through the seam the bridge reads through — `engine.write` on the sending
  end, `engine.claim` on the receiving one — rather than reaching into the
  tables. A test that takes a different path asserts a path nothing takes.
- **Nothing on a link is acknowledged**, so there is often no handshake to wait
  on: a surface sends continuously, and a test that has to wait for a
  subscription to cross should keep sending rather than wait for a signal that
  does not exist.
- `network::seeded` is a written-out counter-based generator for the two places
  livemix reads bytes it did not write (the datagram parser, the handover). Not a
  fuzzer: it runs with every other test and a failure comes with a seed.

## Incremental Development Workflow
Loop for any change:
1. `cargo check --all-features`
2. `trunk build --config Trunk.toml` (before e2e)
3. `cargo test --test e2e`
4. Iterate in small, focused commits.

Fix compile errors immediately; keep warnings near zero; rely on broadcasts instead of optimistic UI unless explicitly required.

Questions / unclear areas? Open an issue or ask to expand a section before implementing large changes.
