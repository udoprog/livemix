# Viewport-Aware Context Menu Positioning Plan

Goal: Ensure the control group context menu always stays fully within the viewport using pure CSS (no JS layout calculations beyond setting anchor coordinates as CSS custom properties).

## Constraints
- No JS measurement logic (avoid `getBoundingClientRect` for placement decisions). Only capture initial click/anchor coordinates.
- Use `position: fixed` so menu is independent of scrolling containers.
- Clamp menu inside viewport with CSS math + custom properties.
- Avoid layout shift; menu should open at pointer location unless it would overflow.
- Support future theming and animation without changing core positioning.

## Data Inputs
Set these CSS custom properties on the menu root element (inline style or dataset -> style mapping):
- `--menu-anchor-x`: Raw screen X (px) from event (clientX)
- `--menu-anchor-y`: Raw screen Y (px) from event (clientY)

Optional (for anchor offset refinement later):
- `--menu-offset-x`: default 0
- `--menu-offset-y`: small vertical spacing (e.g. 4px) below cursor

## Core CSS Formula
```css
.menu {
  position: fixed;
  inset: 0 auto auto 0; /* establish top-left origin at 0,0 */
  transform: translate(
    min(var(--menu-anchor-x), calc(100vw - 100%)),
    min(var(--menu-anchor-y), calc(100vh - 100%))
  );
}
```
Adjust to include offsets:
```css
transform: translate(
  min(calc(var(--menu-anchor-x) + var(--menu-offset-x)), calc(100vw - 100%)),
  min(calc(var(--menu-anchor-y) + var(--menu-offset-y)), calc(100vh - 100%))
);
```

## SCSS Integration Steps
1. Create a dedicated block class in `_control_groups.scss` (e.g. `.control-group-menu` if not already distinct).
2. Add positioning styles with variables & fallbacks:
   - Provide fallback values to avoid invalid `translate` before variables are set: `--menu-anchor-x: 0px;` etc.
3. Remove any existing absolute positioning tied to parent containers; ensure no ancestor sets `overflow: hidden` that would clip fixed element (should not matter, but verify).
4. Add max dimensions / intrinsic sizing rules if necessary (`max-height: 80vh; overflow-y: auto;`).
5. Add subtle opening animation that does not affect measured size (use opacity + scale with transform-origin top-left). Ensure animation does not interfere with final transform (use a wrapper or combine scale after translate via `translate(...) scale(1)`).

## Yew Component Changes
1. On context menu open event (likely `oncontextmenu` or click on trigger):
   - Prevent default if using native context event.
   - Capture `client_x`, `client_y` from the event.
   - Store them in component state.
2. Render menu portal (if using a portal) or at root so `position: fixed` works reliably.
3. Apply inline style string or `AttrValue` with computed CSS variables:
   - Example: `style={format!("--menu-anchor-x:{}px;--menu-anchor-y:{}px;--menu-offset-y:4px;", x, y)}`
4. Ensure rerenders do not reset position unless a new open is triggered.
5. Close logic remains unchanged (click outside / escape key).

## Accessibility Considerations
- Focus first focusable item when menu opens (after render) to allow keyboard navigation.
- Close on `Escape`.
- Use `role="menu"` and `role="menuitem"` semantics if appropriate.

## Edge Cases
- Very small viewport (menu taller than viewport): allow vertical scroll inside (`max-height: calc(100vh - 8px); overflow-y: auto;`).
- Rapid open/close flicker: debounce state if necessary; likely not needed initially.
- Opening near right/bottom edges: transform clamp handles it automatically.

## Testing Checklist
- Open menu at each corner of viewport; verify full visibility.
- Resize window smaller after opening; menu should remain within (fixed positioning keeps it pinned, clamp not recomputed—but acceptable). Optional enhancement: recompute on resize by storing last click and forcing a state update.
- Scroll page (if any scrollable content); menu remains anchored to viewport location.
- Verify no horizontal scrollbar introduced by off-screen positioning.

## Optional Enhancements (Defer)
- Auto-flip transform-origin based on overflow (for directional scale animation).
- Recompute on `resize` / `orientationchange`.
- Add offset so pointer isn't directly over first actionable item (`--menu-offset-y: 6px`).
- Theming via CSS vars for background, border, shadow.

## Implementation Order
1. SCSS changes (add class + positioning rules).
2. Yew state adjustments to capture click coordinates.
3. Inject CSS variable styles into rendered menu.
4. Manual cross-browser test (Chromium, Firefox).
5. Add plan file (this document) to repo.
6. (Optional) Add simple Yew component test if infrastructure exists (probably skip for now).

## Acceptance Criteria
- Menu never overflows viewport when opened at any point.
- No JS DOM measurement (just uses event coordinates).
- No regressions in existing menu styling/functionality.
- Works with multiple sequential openings at different locations.

