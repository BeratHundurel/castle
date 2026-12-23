# Layout, Measurement, and Scrolling

Load this reference when changing geometry-dependent behavior, overlays, virtualization, editors, resize handles, charts, alignment, overflow, or scrolling.

## Prefer layout over measurement

Most UI should use GPUI layout rather than measuring itself. Measurement is a deep behavior tool for popups, virtualization, editors, resize handles, charts, and similar components whose correctness depends on resolved geometry.

- Put measurement and geometry in the layer that owns the behavior.
- Observe bounds in prepaint only when ordinary layout cannot express the relationship.
- Never mutate unrelated application state every prepaint.
- Treat measured data as frame- or revision-scoped. It can become stale after typography, rem size, width, theme, display scale, or content changes.
- Centralize shared geometry such as popup flipping and viewport clamping so every overlay follows the same edge policy.

When measurement must persist beyond the current phase, define the revision or complete set of inputs that validates it. Notify only the behavior owner when a meaningful geometry result changes; do not create a prepaint-notify loop.

## Construct alignment invariants

Prefer construction over correction. Sibling regions should consume the same spacing token or shared inset instead of repeating equivalent literals.

Add geometry assertions or visual regression coverage for critical repeated edges, columns, and gaps. Exercise more than the default window configuration: rem zoom and display scaling can turn fractional coordinates into a one-physical-pixel drift even when the default screenshot looks aligned.

Measure the resolved result when reviewing precision, but do not encode a measured correction as a raw `px(...)` nudge. Trace the mismatch to duplicated padding, nested insets, border ownership, font metrics, or rounding, then fix the structural owner.

## Assign one scroll owner

Every scrollable region must have one owner.

- In flex layouts, apply `min_w_0()` or `min_h_0()` to the flexible child that is allowed to shrink.
- Avoid accidental nested scrolling. If nesting is intentional, define the viewport and axis owned by each region and route wheel input to the intended axis.
- Preserve platform and wasm differences when an input or scrolling API is not portable.
- Keep content inset inside the scroll owner.

Attach `Scrollable` to the element that owns the full panel, editor, or window viewport so its scrollbar resolves against the region edge. Do not wrap the scroll owner in a padded container merely to inset its content. A scrollbar floating between content and the panel boundary usually reveals the wrong scroll owner or padding on the wrong layer.

## Keep viewport overlays fixed

Scrollbar overlays must be outside the subtree that receives the content's scroll offset. For a manually tracked viewport, use a fixed relative container with the scroll viewport and an absolute scrollbar overlay as siblings. Paint the overlay after the content so row backgrounds cannot cover it. Adding `.relative()` or moving the scrollbar to the last child of the scrolling element only addresses positioning or paint order; it does not prevent the overlay from scrolling with the content.

Use the same scroll handle for content and scrollbar. Prefer its viewport bounds for scrollbar geometry. Use `viewport_from_layout()` only when the scrollbar's layout bounds actually match the fixed viewport; a scrolling child's bounds or an outer container including borders/padding can differ. Inspect the current implementation of `Scrollable`/`vertical_scrollbar` before choosing a helper: the helper's name alone does not establish whether its overlay is outside the scrolled subtree.

## Verify scroll endpoints and coordinates

For changes to scrolling or viewport overlays, test the affected geometry with `VisualTestContext` when pure geometry tests cannot establish it. Exercise overflowing content and content that fits, including the top, an intermediate offset, the bottom, and return to the top.

- At the bottom, the final row must be reachable and fully visible when it fits within the viewport. Check for unintended trailing space and content clipped by borders, padding, or footers. At the top, the first row must be reachable again with its original inset.
- Compare overlay origin relative to viewport origin before and after scrolling, and check its size against the intended viewport. Window/dialog movement can change absolute screen coordinates without breaking anchoring. At maximum scroll, verify the thumb reaches the end of its track within the component's defined insets.
- Verify wheel scrolling and scrollbar pointer interaction separately from anchoring. Content movement and a clickable track can both pass while the overlay drifts. For a reported geometry bug, make the regression fail on the old layout and pass on the fix; keep stable selectors for viewport, overlay, and endpoint rows.

Use the relevant window sizes, rem zoom, and display scales for geometry-sensitive changes. Report automated geometry checks and live visual review separately; passing pointer/scroll tests does not establish visual correctness.

## Review contract

Before finishing, identify:

1. The layout and overflow owner for each affected region.
2. Why ordinary GPUI layout is insufficient for every measurement.
3. The phase or revision that bounds each measured value's validity.
4. The shared owner for reusable overlay and viewport geometry.
5. The single scroll owner, axis, wheel-routing behavior, shrinkable flex child, and content-inset location.
6. Geometry or visual coverage at relevant window sizes, rem zoom, and display scales.
7. Scroll endpoint reachability, overlay bounds relative to the viewport, and thumb position at maximum scroll.
