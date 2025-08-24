# Control Group Support For Buses (Master Gain)

Goal: Allow buses (their master gain) to participate in control groups alongside existing targets (ports, bus links) so that adjusting one bus in a group applies to all grouped bus masters.

## Scope (MVP)
Included:
- New `ControlTarget::Bus { id: BusUuid }` variant (additive, backwards compatible)
- Backend: group membership + state fan‑out for bus master gain
- Frontend: show group badges and context menu for buses; allow assign/unassign/new/remove-all from UI
- Persistence: include bus targets in control group save / load cycle
- Tests: minimal e2e verifying grouped bus gain propagation

Excluded (defer):
- Bus mute / solo grouping (not yet modeled at bus master level)
- UI differentiation beyond simple token color/icon polish
- Mixed-target bulk editing UX improvements (beyond existing generic behavior)
- Migration tooling (additive enum change requires none)

## Data Model & API Changes
1. Add variant to `api::ControlTarget`:
   ```rust
   Bus { id: BusUuid },
   ```
   Annotate with `#[musli(Text, name = "bus")]`.
2. No new endpoints; existing `CreateControlGroup`, `UpdateControlGroup`, `RemoveControlGroup` carry the new target variant.
3. Events (`ControlGroupCreated/Updated/Removed`) automatically support new target.
4. Config: control groups already persist a list of `ControlTarget`; additive variant is transparently serialized.

## Backend Changes
### Shared State (`shared/shared.rs`)
- Extend all `match ControlTarget` arms (`update_state`, control group assign/unassign/remove) to handle `Bus { id }`.
- In `update_state`, for `Bus { id }`: mutate `bus.gain` via closure and emit `ClientEvent::BusUpdated(id)`.
- Control group expand logic (`assignments`) already generic — no structural change needed; just ensure rebuild includes Bus targets.
- On bus removal (if such path exists & currently not notifying control group logic) call `remove_from_all_control_groups(ControlTarget::Bus { id })` before discarding the bus (verify and add if missing).

### Web Handler (`web.rs`)
- Only exhaustiveness: add variant handling in any `match` that decodes or logs targets (likely none beyond compile errors).

### Config (`config.rs`)
- Ensure no filtering based on variant; sorted output remains stable because `Ord` derives include new variant deterministically.

### Client Event Pipeline
- `ClientEvent::ControlTargetAssigned/Unassigned/Removed` already carry a `ControlTarget`; once variant added, broadcasts work automatically.

## Frontend Changes
### State (`web/src/state.rs`)
- Add exhaustive matching where necessary (should compile-fail guidance for missing arms).

### Control Group Menu & Tokens (`components/control_groups.rs`)
- In `render_member_tokens` add branch for `ControlTarget::Bus { id }` -> token labeled with summarized bus name (e.g. `B` or first char). Title: `Bus: <name>`.
- Reuse existing token classes; optionally introduce `.control-group-bus-master-token` (defer styling polish or reuse `.control-group-port-token` with different background for now).

### Bus UI (where buses are rendered in `main.rs`)
- Inject control group controls (badge + button + menu) similar to `render_control_group_ui` for ports. Either:
  - Reuse existing function generalized over a `ControlTarget`, or
  - Duplicate minimal logic with bus target.
- Capture click coordinates for menu (reuse fixed-position CSS variables scheme already implemented for ports).

### Gain Update Path
- Wherever bus gain slider (or control) emits state changes, wrap target as `ControlTarget::Bus { id }` and route through existing `UpdateState` / websocket request that ends up calling `Shared::update_state`.
- If bus master gain currently updated via a bus-specific API bypassing control group logic, refactor to use the shared update path (or add a tiny wrapper that internally calls `update_state(ControlTarget::Bus { id }, ...)`).

## Styling
- Ensure `.control-group-menu` already global (fixed) — no changes needed.
- Add optional SCSS:
  ```scss
  .control-group-bus-master-token { background: $warning-color; }
  ```
  (Only if distinct styling desired; safe to defer.)

## UX Notes
- Mixed groups (Bus + Port + BusLink) simply apply the same incoming adjustment function separately.
- Order of application inconsequential (idempotent pure field assignments).

## Edge Cases
| Case | Behavior |
|------|----------|
| Bus removed while in group | Removal triggers group pruning if last member; broadcast `ControlTargetRemoved` for bus target |
| Adjust bus with no groups | Only that bus updates (current behavior) |
| Group contains disabled BusLinks + Bus | Non-linked state still updates bus; link enabled flag unaffected |
| Large group updates | Linear over members; scale acceptable given typical small group sizes |

## Testing Plan
1. Unit-like (optional): Add a test invoking `Shared::create_control_group` with a bus target, then `update_state` on that target and assert all grouped bus gains changed.
2. E2E:
   - Start app with at least two buses.
   - Create control group from Bus A.
   - Assign Bus B to same group.
   - Change Bus A gain; assert BusUpdated events for both reflect new gain.
   - Unassign Bus B; change Bus A gain again; assert only Bus A changes.
3. Regression: Existing port / bus link grouping still functions (smoke via current e2e tests + manual check).

## Incremental Steps (Execution Order)
1. Add enum variant to `api::ControlTarget` + derive attributes.
2. `cargo check --all-features` (fix exhaustive matches backend).
3. Implement backend bus variant handling in `update_state` + control group methods.
4. Update broadcasts (compile will force it if any missing arms).
5. Frontend: adjust matches (`render_member_tokens`, event handlers, badge rendering) & add bus control group UI.
6. Wire bus gain update path through `ControlTarget::Bus`.
7. Add / adjust SCSS (optional token class).
8. Build (`trunk build`) + run server manually; create group & test interactive behavior.
9. Add e2e test (if feasible) covering grouped bus gain.
10. Final pass: save config and verify bus target persists (`livemix.json` diff shows new variant).

## Risk & Mitigation
| Risk | Mitigation |
|------|------------|
| Forgotten match arm leads to silent no-op | Rely on Rust exhaustive matching; do not use `_` catch-alls when extending |
| Mixed-group duplicate updates | Dedup already performed in `rebuild_all_assignments` (sort + dedup) |
| Config ordering instability | Sort maintained; additive variant preserves deterministic iteration |
| Frontend stale CSS when adding token | Keep styling minimal; fallback to existing classes |

## Rollback Strategy
- If issues arise, revert enum addition and related match arms; no data migration needed.
- Control groups containing Bus targets in persisted configs become unknown only if variant removed; thus avoid storing until confidence high (optional feature gate during development if desired).

## Follow-Ups (Post-MVP)
- Add bus master mute/solo and include them in grouped state function.
- Distinct icons per target kind in menu for quicker scanning.
- Bulk action indicators (e.g. partial states) in grouped UI.

---
Prepared for implementation. Proceed with Step 1 (enum variant) when approved.
