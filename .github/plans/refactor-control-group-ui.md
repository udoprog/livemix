Refactor Plan: Consolidate duplicated control group UI logic between `slider.rs` and `ports.rs`

Goal
Eliminate duplication by introducing a single stateful struct component `ControlGroupSection` that encapsulates: badge + button + menu rendering, open/close & coordinate logic, AND the websocket interactions for creating / assigning / unassigning / removing control groups for a given `ControlTarget`.

Updated Constraints (per latest guidance)
- Do NOT generalize beyond `ControlTarget` (component is specific to it).
- Internalize all menu open/close + coordinate logic (no controlled/open props exposed initially).
- Move websocket request logic from `ports.rs` into the new component; `slider.rs` never handled WS directly (used callback) so that duplication also disappears.
- Component must be a struct component (not a function component) to hold request handles & context state.

Scope
- UI: `ControlGroupBadge`, `ControlGroupButton`, `ControlGroupMenu` composed internally.
- State: open flag, click coordinates, pending ws::Request handles.
- Context access: `ws::Handle`, `Global` (to inspect current group membership to decide assign vs unassign).
- Error propagation: optional callback prop `onwebsocketerror` (noop default) to bubble errors upward consistently with existing pattern.

Non-Goals
- No styling changes.
- No API surface changes to backend.
- No general abstraction for other future target kinds.

Current Duplication Summary
- `slider.rs`: local bool + coordinates + callback-based emission.
- `ports.rs`: per-port HashSet/HashMap + websocket request logic for create/update/remove + helper function to render UI.

Target Design: `ControlGroupSection`
Props (initial):
   - `target: ControlTarget`
   - `#[prop_or_default] pub onwebsocketerror: Callback<ws::Error>` (default noop)
State (struct fields):
   - `open: bool`
   - `coordinates: Option<(i32,i32)>`
   - `ws: ws::Handle`, `_ws_handle: ContextHandle<ws::Handle>`
   - `global: Global`, `_global_handle: ContextHandle<Global>`
   - `create_control_group: ws::Request<api::CreateControlGroup>`
   - `update_control_group: ws::Request<api::UpdateControlGroup>`
   - `remove_control_group: ws::Request<api::RemoveControlGroup>`
Messages:
   - `Msg::SetWs(ws::Handle)` / `Msg::SetGlobal(Global)`
   - `Msg::WebSocketError(ws::Error)`
   - `Msg::ToggleMenu(bool, Option<(i32,i32)>)`
   - `Msg::Assign(GroupSelect)` (drives create / update / remove requests)
   - `Msg::OnCreate(ws::Packet<api::CreateControlGroup>)`
   - `Msg::OnUpdate(ws::Packet<api::UpdateControlGroup>)`
   - `Msg::OnRemove(ws::Packet<api::RemoveControlGroup>)`

Behavior
1. Button click captures coordinates -> `ToggleMenu(!open, Some(coords))`.
2. Close (menu backdrop) -> `ToggleMenu(false, None)`.
3. Assign(New): send `CreateControlGroupRequest { target }`.
4. Assign(Toggle(group_id)): determine membership by inspecting `global.control_groups().borrow().groups_of(target)`; choose `Assign` or `Unassign` action; send `UpdateControlGroupRequest`.
5. Assign(RemoveAll): send `RemoveControlGroupRequest { target }`.
6. After successful request response, keep menu open (for successive operations) EXCEPT close on `RemoveAll` or explicitly after a toggle (matching prior UX in slider & ports). Implementation detail: replicate existing behavior (close after any selection) for simplicity; refine later if needed.
7. All websocket errors forwarded via `onwebsocketerror`.

Migration Steps
Step 1: Add `control_group_section.rs` with component + compile unused.
Step 2: Update `slider.rs`:
   - Remove fields: `control_group_menu_open`, `menu_coordinates`.
   - Remove messages: `ToggleControlGroupMenu`, `AssignToGroup`.
   - Remove prop: `oncontrolgroup` & `control_target` remains (only render component if Some(target)).
   - Insert `<ControlGroupSection target={target} />` where previous UI resided.
Step 3: Update `ports.rs`:
   - Remove: fields `control_group_menus_open`, `menu_coordinates`, request fields for control groups.
   - Drop related message variants & match arms.
   - Replace `render_control_group_ui` invocations with `<ControlGroupSection target={ControlTarget::Port { id: port_id }} onwebsocketerror={ctx.props().onwebsocketerror.clone()} />`.
   - Delete `render_control_group_ui` helper.
   - Prune unused imports.
Step 4: Build & fix warnings, ensure no lingering unused message variants.
Step 5: Add/adjust minimal e2e test to open a control group menu for a port and create a group (exercise new component path).

Edge Cases / Parity Checklist
- Assign/unassign toggles correctly reflect current membership state via `Global`.
- RemoveAll closes menu.
- Menu coordinates still used for positioning.
- Slider functionality unchanged (gain, mute, solo unaffected).
- No leftover unused websocket request logic in `ports.rs`.

Testing Plan
1. After Step 1: `cargo check --all-features` (component compiles).
2. After Step 2 & 3 individually: `cargo check --all-features` + `trunk build --config Trunk.toml`.
3. Run existing e2e test (`test_rename_bus`).
4. Add new e2e test: `test_control_group_port_menu` (open menu, create group, assert badge update / response event).

Incremental Commit Sequence
   1. Add component file.
   2. Migrate slider.
   3. Migrate ports + remove helper.
   4. Add e2e test.
   5. Cleanup warnings.

Risk Mitigation
- Keep old code until each consumer migrated (do ports last).
- Frequent compilation checks to catch missing imports / context errors early.

Done Criteria
- All duplication removed; only `ControlGroupSection` owns control group UI + WS logic.
- All tests (including new control group e2e) pass.
- No unused code or stale message variants.
