# Control Group E2E Test Plan

Goal: Add reliable end-to-end (browser + websocket) tests covering control group lifecycle (create / assign / unassign / remove-all) for both Port and BusLink targets, then (phase 2) verify state propagation (gain / mute / solo) across grouped members.

## Phases
1. Instrumentation & selectors (hooks, data-test attributes)
2. Lifecycle tests (Ports & BusLinks)
3. Propagation tests (Ports & BusLinks)
4. (Optional) Persistence / negative / stress extensions

## 1. Instrumentation (Frontend Hooks)
Add `crate::e2e::trigger` calls inside `ControlGroups::update` after successful decode:
- OnCreate -> `on-create-control-group`
- OnUpdate -> `on-update-control-group`
- OnRemove -> `on-remove-control-group`

No new page events; existing page-level `page` is sufficient.

## 2. Stable Selectors (data-test Attributes)
Add non-styling attributes to stabilize DOM queries:
- Control group button: `data-test="control-group-button"`
- Menu root: `data-test="control-group-menu"`
- Group row item: `data-test="control-group-item"` (optional `data-id="<group_uuid>"` later)
- New group button: `data-test="control-group-new"`
- Remove-all button: `data-test="control-group-remove-all"`
- Badge: `data-test="control-group-badge"`
- Slider root (when `control_target` present): `data-test="slider"`
  - `data-target-type="port" | "bus-link"`
  - Port: `data-port-id`
  - Bus link: `data-bus-id`, `data-link-from`, `data-link-to`
- Slider controls (needed for propagation):
  - Gain value container (or display span): `data-test="gain-value"`
  - Mute button: `data-test="mute"`
  - Solo button: `data-test="solo"`

Selectors must be additive (no layout or style reliance). Avoid changing existing class names to prevent CSS regressions.

## 3. Test File Organization
Create `crates/web/tests/control_groups.rs` (imports `mod framework;`).
Keep lifecycle (Phase 1) and propagation (Phase 2) tests in same file but behind separate functions so Phase 2 can land in later PR if desired.

### Helper Functions (inline in test file)
- `async fn open_control_group_menu(scope: &WebElement)`
- `async fn click_new(scope)`
- `async fn toggle_first_group(scope)` (or parameterized by index)
- `async fn click_remove_all(scope)`
- `async fn wait_badge_count(scope, expected)`
- `async fn find_port_row(driver, name) -> WebElement`
- `async fn enable_routing_link(driver, from_name, to_name)` (Routing page)
- `async fn find_slider_by_link(driver, from_name, to_name) -> WebElement` (Mix page)
- `async fn poll_until<F, T: Display>(desc, timeout, interval, f) -> Result<()>` (generic polling)

## 4. Test Scenarios (Phase 1: Lifecycle)

### Test A: Port Control Group Lifecycle
1. Navigate to Ports page: `driver.navigate_to("page-ports", "Ports")`.
2. Ensure at least one port exists (add via existing AddPort UI if needed). Optionally add two ports (input + output) but lifecycle only needs one.
3. Locate port row; within row click `data-test="control-group-button"`.
4. In menu click `data-test="control-group-new"`; wait `wait_trigger("on-create-control-group")`.
5. Assert one badge appears in that row (`data-test="control-group-badge"`).
6. Reopen menu, click first `data-test="control-group-item"`; wait `on-update-control-group`; assert zero badges.
7. Reopen menu; create group (badge count 1). Create second group (again new + wait) -> badge count 2.
8. Reopen menu; click remove-all button (`data-test="control-group-remove-all"` appears only when >1 group) -> wait `on-remove-control-group`; assert badge count 0.

### Test B: BusLink Control Group Lifecycle
1. Ensure at least one input and two outputs exist (add ports if needed).
2. Navigate to Routing page: `driver.navigate_to("page-routing", "Routing")` (if separate nav item; else use existing path).
3. Enable a link (checkbox) for main bus (input→output). Record from and to port names.
4. Navigate to Mix page, select bus "main" (click bus button). Poll until a slider with matching from/to appears (match using `data-target-type="bus-link"` plus link attributes or textual labels).
5. On that slider: open control group menu, create group, wait on-create, assert one badge inside slider scope.
6. Toggle group off (first item), wait on-update, assert zero badges.
7. Create two groups, assert two badges.
8. Remove all, wait on-remove, assert zero badges.

## 5. Polling & Synchronization Strategy
- Each websocket action must be followed by `driver.wait_trigger(...)` with expected string.
- For appearances (slider after enabling link) use `poll_until` (interval 50ms, timeout 2s).
- For badge counts, repeatedly query within scope until stable / meets expected (interval 30–50ms, timeout 1s).
- Fail with descriptive error including expected vs actual counts or missing selectors.

## 6. Phase 2: Propagation Tests

### Test C: Port Propagation (Gain / Mute / Solo)
1. Create two ports (same direction that yields sliders in Mix; e.g. two outputs) if not present.
2. Assign both to same control group: open menu on first slider, create group, then open menu on second slider, click the existing group (assign). Wait for each on-create / on-update event.
3. Adjust gain on first slider: locate gain UI (may need JS to set underlying input value then dispatch `input` / `change`).
4. Poll second slider's `data-test="gain-value"` until it matches (or within tolerance if float; decide string exactness).
5. Click mute on first slider; poll mute button state (e.g. presence of `active` class) on second until matches.
6. Click solo on first; poll second.

### Test D: BusLink Propagation (Gain / Mute / Solo)
1. Enable two distinct bus links (e.g. same input to two outputs, or two separate pairs) on main bus.
2. On Mix page, create control group for first link, then assign second link.
3. Perform gain, mute, solo changes on first link; poll second link slider reflect changes.

### Additional Selectors / Hooks (if missing)
- Ensure gain numeric text or attribute: if absent add a small span inside slider with current gain (rounded) `data-test="gain-value"`.
- Mute / solo buttons already exist (add `data-test` attributes).

### Propagation Validation Logic
- Gains: parse text / attribute as f32; allow small epsilon (e.g. 0.001). If not available, rely on displayed percent.
- Mute / Solo: infer from class list (e.g. contains `active`) or aria-pressed; if neither exists, add `data-state="on|off"`.

## 7. Edge / Race Considerations
- Menu closes after RemoveAll; reopen explicitly for further actions.
- RemoveAll only visible with >1 group membership.
- Slider might not exist if link disabled; test must ensure enable step succeeded before navigating to Mix.
- Propagation may have slight async delay; polling abstracts this instead of fixed sleeps.
- Avoid issuing new WS request before prior response awaited to keep deterministic ordering.

## 8. Implementation Order
1. Hooks + basic selectors (button, menu, items, new, remove-all, badge).
2. Add lifecycle tests (A, B) and verify they pass.
3. Add extended selectors (slider root metadata, gain-value, mute/solo data-test tags).
4. Add propagation tests (C, D); ensure existing ones still pass.
5. Optional enhancements (persistence, negative tests) as follow-up.

## 9. Quality Gates per Step
- `cargo check --all-features`
- `trunk build --config Trunk.toml`
- `cargo test --test e2e` (headless)
- (Optional debug) run with `E2E_HEADLESS=0` for interactive verification.

## 10. Helper Implementation Notes
- Prefer scoping element searches: first locate row/slider WebElement then call `find_all(By::Css("[data-test=control-group-badge]"))` within it.
- `poll_until`: generic future that retries predicate returning `Option<T>` or `bool`; break early when satisfied.
- When creating two groups quickly, wait for first create response before sending second.

## 11. Future Extensions (Optional)
- Persistence: restart `Session`, reconnect, assert groups restored from config.
- Negative: unassign one member; ensure no propagation to it when changing others.
- Stress: rapid assign/unassign loop to detect race conditions.
- Visual snapshot (not automated) for menu layout integrity.

## 12. Risk Mitigation
- Add only additive attributes to avoid CSS regressions.
- Minimal JS injection; use WebDriver interactions except for gain slider if necessary.
- Keep timeouts modest (10s global already in framework) but per wait shorter (≤2s) to fail fast.

## 13. Summary
This plan introduces deterministic synchronization hooks, stable selectors, and structured tests to validate both lifecycle and functional behavior of control groups for ports and bus links. Phase 1 ensures membership operations work; Phase 2 confirms that grouped controls propagate state uniformly, aligning with backend expectations.
