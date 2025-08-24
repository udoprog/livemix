# Refactor Plan: Move WebSocket Integration Into `Mix` Component

Goal: Localize interactive mixing (gain / mute / solo + control group assignment) websocket request logic inside the `Mix` component instead of routing through the root `App` component. This reduces prop drilling (`onportstate`, `onbusportstate`, `oncontrolgroup`) and keeps mix‑related behavior co-located with its UI.

## Current State (Baseline)
Root `App` component:
- Owns `ws::Service`, `ws::Handle`, listeners for `api::State` / `api::Samples` / connection state.
- Exposes callbacks to `Mix` (`onportstate`, `onbusportstate`, `oncontrolgroup`) which translate UI actions into websocket requests (`UpdateState`, `Create/Update/RemoveControlGroup`).
- Broadcast events mutate shared `Global` state which is propagated via context; `Mix` re-renders reactively.

`Mix` component:
- Pure presentation + local navigation; emits state changes upward.
- Knows nothing about websocket request lifecycle or error handling.

## Target State
`Mix` component:
- Consumes `ws::Handle` directly from context (already provided) and issues requests for:
  - `UpdateStateRequest` (for `ControlTarget::Port` and `ControlTarget::BusLink`).
  - `CreateControlGroupRequest` / `UpdateControlGroupRequest` / `RemoveControlGroupRequest`.
- Manages in‑flight request handles locally (mirroring patterns in `Ports` / `Buses` components).
- Owns control group assignment menu interactions without delegating to parent.

Root `App` component:
- Retains responsibility for:
  - Establishing the websocket connection & listeners.
  - Translating broadcast events into `Global` / `GlobalSamples` state and bumping versions.
  - High‑level routing & status (connected / ready / error messages).
- Drops mix‑specific message variants and properties (`UpdateState`, `AssignToGroup`, etc.).

## Non‑Goals
- Changing how global state is stored or broadcast events are processed.
- Introducing new API endpoints (reuse existing ones).
- Altering control group data structures or semantics.

## Constraints / Considerations
- Preserve existing e2e tests (they reference `page-mix` + responses). Adjust selectors only if absolutely necessary.
- Avoid duplicating request code already implemented elsewhere; follow consistent naming: `update_state`, `create_control_group`, `update_control_group`, `remove_control_group`.
- Keep message enum in `Mix` minimal and cohesive (port vs link updates, control group actions, internal UI events).
- Ensure no regression in deferred bump logic (`bump_when_ready`) which remains in root.

## Step-by-Step Execution
1. Add request handle fields to `Mix` (same struct pattern as `Ports` / `Buses`):
   - `update_state: ws::Request<api::UpdateState>`
   - `create_control_group: ws::Request<api::CreateControlGroup>`
   - `update_control_group: ws::Request<api::UpdateControlGroup>`
   - `remove_control_group: ws::Request<api::RemoveControlGroup>`
2. Extend `Mix::Msg` with variants mirroring current root usage:
   - `UpdateState(ControlTarget, MixPortState)`
   - `OnUpdateState(ws::Packet<api::UpdateState>)`
   - `AssignToGroup(ControlTarget, GroupSelect)`
   - `OnCreateControlGroup(ws::Packet<api::CreateControlGroup>)`
   - `OnUpdateControlGroup(ws::Packet<api::UpdateControlGroup>)`
   - `OnRemoveControlGroup(ws::Packet<api::RemoveControlGroup>)`
3. In `Mix::create`, acquire `ws::Handle` from context (already available indirectly through `Global`; add a separate context acquisition like other components do) and initialize empty request handles.
4. Replace slider callbacks:
   - Instead of lifting `(PortUuid, MixPortState)` to parent, directly dispatch `Msg::UpdateState` with appropriate `ControlTarget` (Port or BusLink).
   - Forward control group menu actions to `Msg::AssignToGroup` (no prop drilling of `oncontrolgroup`).
5. Implement `Msg` handlers:
   - `UpdateState` => build and send `UpdateStateRequest`; store returned request handle; no immediate state mutation (await broadcast echo as today).
   - `AssignToGroup` replicates logic currently in root for toggle/new/remove‑all (query group membership from `Global` context).
   - `On*` responses simply decode `api::Empty` and optionally trigger e2e markers (parity with existing behavior; may omit if not used).
6. Remove `onportstate`, `onbusportstate`, `oncontrolgroup` props from `Mix` component definition and parent invocations in `main.rs`.
7. Delete related `Msg` variants in root `App` (`UpdateState`, `OnUpdateState`, `AssignToGroup`, `OnCreateControlGroup`, `OnUpdateControlGroup`, `OnRemoveControlGroup`).
8. Simplify route switch in `App::view`: instantiate `<Mix ready={ready} />` (optionally with `bus={bus_id}`) only.
9. Run `cargo check --all-features`; fix compilation errors (missing imports, context acquisition, unused code removal).
10. Run `trunk build --config Trunk.toml --release` and `cargo test --test e2e` to confirm no regressions.
11. Clean up dead code or unused fields from `App` (remove request fields referencing removed messages if any were present—currently root stores these handles; after refactor only `service` / listeners remain for mix interactions).

## Edge Cases / Testing
- Rapid successive slider changes: ensure request reuse pattern (new handle overwrites old) identical to previous behavior; backend processes last value broadcast; UI remains responsive via internal slider state (unchanged).
- Control group menu open during navigation to another bus: verify that component unmount closes menu (local state discard—no special action needed).
- Assigning/unassigning groups still works with multi-target groups (logic reused verbatim).

## Risks & Mitigations
| Risk | Mitigation |
|------|------------|
| Missed removal of root message variants leading to dead code | Use exhaustive search for `AssignToGroup` and `UpdateState` in `main.rs` after refactor |
| Forgot to add `ws::Handle` context acquisition in `Mix` | Compilation will fail when calling `self.ws.request` |
| E2E tests rely on prior message ordering | Keep semantics identical (no optimistic local updates) |

## Follow-Up Opportunities (Optional After Merge)
- Further localize slider logic by extracting a `use_mix_actions` hook (if adopting function components in the future).
- Coalesce request error reporting inside `Mix` (surface toast / inline error) instead of only root error bar.
- Evaluate merging bus link slider code path with port sliders via generic helper to reduce duplication.

---
Prepared for implementation. Proceed with Step 1 (add request handles + msgs in `Mix`) then remove root wiring.
