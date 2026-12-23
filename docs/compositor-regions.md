# Compositor region hints and layered backdrops

GPUI exposes a feature-agnostic way for an application to attach rounded,
tagged regions to a window surface and to split a window into a base content
surface plus a transparent overlay surface. The compositor owns the effect
math. GPUI only carries geometry, corner radius and an opaque tag string.

## Client API

```rust
use gpui::{
    CompositorLayer, CompositorLayerSplit, CompositorRegion, compositor_layer,
};

window.set_compositor_regions(&[
    CompositorRegion::new(24., 24., 640., 64., 32., "glass"),
    CompositorRegion::new(40., 40., 120., 40., 20., "frost"),
]);

// Optional two-surface split.
window.set_compositor_layer_split(CompositorLayerSplit::OVERLAY);

// During paint, route a subtree to the overlay scene.
div()
    .size_full()
    .child(base_content)
    .child(compositor_layer(CompositorLayer::Overlay, overlay_ui));
```

- Regions are surface-local logical pixels. GPUI removes invalid and empty
  regions, clips them to the current viewport, clamps the radius to half the
  shorter side and keeps at most `MAX_COMPOSITOR_REGIONS` (64) in order.
- Repeated identical lists are ignored. Replacing the list updates pending
  protocol state; it applies on the next `wl_surface.commit` and persists
  until replaced. An empty list clears it.
- Hints target the overlay surface while the layer split is enabled, and the
  base surface otherwise.
- `Window::cursor_light_position()` returns the compositor cursor light in
  compositor logical coordinates. `Window::observe_cursor_light()` notifies
  observers when it moves or clears.
- `CompositorLayerSplit::OVERLAY` gives the overlay an empty input region, so
  pointer input passes to the base surface. Use
  `CompositorLayerSplit::INTERACTIVE_OVERLAY` when the overlay surface should
  receive pointer input. Keyboard focus stays on the base toplevel surface.
- Without a supporting protocol global, all calls are no-ops and the
  application keeps its normal static tint/rim rendering.

## Protocol extension

The client implementation in `crates/gpui_platform_linux/protocols/meniscus-v1.xml`
extends `meniscus_material_manager_v1` from version 2 to version 3. Older
peers can keep calling `set_material`.

```xml
<interface name="meniscus_material_manager_v1" version="3">
  <!-- version 1 set_material and version 2 cursor_light are unchanged -->
  <request name="clear_regions" since="3">
    <arg name="surface" type="object" interface="wl_surface"/>
  </request>
  <request name="add_region" since="3">
    <arg name="surface" type="object" interface="wl_surface"/>
    <arg name="tag" type="string"/>
    <arg name="x" type="fixed"/>
    <arg name="y" type="fixed"/>
    <arg name="width" type="fixed"/>
    <arg name="height" type="fixed"/>
    <arg name="radius" type="fixed"/>
  </request>
</interface>
```

Wire semantics required from the server:

- `set_material` replaces the pending hint with one legacy rectangle and
  clears the pending region list.
- `clear_regions` replaces the pending hint with an empty region list and
  clears the legacy rectangle.
- `add_region` appends one region to the pending list and clears the legacy
  rectangle. `tag` is opaque to the compositor extension; unknown tags may be
  ignored.
- Pending state is double-buffered with the target `wl_surface`. Replacing a
  list is `clear_regions`, then one `add_region` per entry, then a surface
  commit. The server caps the list at 64 entries and clamps radius to half the
  shorter clipped side.
- The v2 single-rectangle request keeps working. The GPUI client falls back to
  `set_material` with the largest region when the server binds below version 3.

## rcomp server changes

The current `rcomp` `meniscus_material_manager_v1` v2 has these gaps:

1. `Hint` stores one `Material { tag, rect, optics }`. It cannot carry a list,
   per-region radius or per-region tag.
2. `scanout/kawase.rs` computes `radius = 12.0 * scale` per rectangle instead
   of reading a client radius.
3. `material::region` returns one rectangle plus an optional mask. Multiple
   regions need one pass list, while sharing one Kawase scratch pyramid per
   output.
4. `material::region` gates on `SurfaceTag::effective(preferences)`, which
   honors reduced transparency and power saver but not `high_contrast`.
   High contrast should also skip blur/refraction and use the static rim path.
5. Subsurface composition must be verified. The overlay layer is a
   `wl_subsurface` child of the window's base surface. The compositor must
   draw base content before the overlay, and the blur source for overlay
   regions must include the base surface below it, not only the output behind
   the window.

Suggested server-side shape:

- Replace `Hint(Option<Material>)` with `Hint { material: Option<Material>,
  regions: Vec<Region> }` and a `Region { tag, rect: [f32; 4], radius: f32 }`.
  Keep `Cacheable` copying pending state on commit. Implement
  `clear_regions`/`add_region` against the pending list; keep `set_material`
  clearing the list and `add_region` clearing the legacy material.
- In `material::region`, return `Vec<MaterialRegion>` clipped per entry using
  the existing surface/output clipping, with the radius clamped after
  clipping. Cap the list at 64.
- In `scanout/kawase.rs`, build one blur scratch for the union of all region
  bounds and padding. Record/scissor each region against the same blurred
  source. Put the region's radius into the shader uniform instead of the
  hardcoded `12 * scale`.
- Apply optics once per region over the raw source. For nested regions (a
  small pebble inside a toolbar region), do not blur already-blurred chrome
  and do not add a second tint or saturation pass. Give the inner region
  stronger bevel refraction/fringe/rim over the same blurred source.
- Keep all per-region passes under one command encoder submit and one damage
  footprint.
- Gate blur and optics on reduced transparency, power saver and high contrast.
  When disabled, skip the blur pyramid and optic displacement; applications
  draw their static tint and rim.
- Publish `cursor_light` to the focused client as today. GPUI exposes the raw
  compositor logical coordinates. A Meniscus adapter that needs window-local
  coordinates must either map them on the client or use a future surface-local
  cursor-light variant.

## Demo

`crates/gpui/examples/compositor_regions.rs` draws:

- a patterned base layer with grid lines, coloured cards and text,
- a transparent overlay with glass chrome, three nested pebble buttons, a
  draggable transparent refraction lens and four toggle buttons,
- toggles for reduced transparency, high contrast, power saver and the
  overlay split,
- the latest `cursor_light` position.

Run it under rcomp:

```sh
cargo run -p gpui --example compositor_regions
```

Expected checks:

- On an rcomp server with the v3 extension: blur and bevel optics appear only
  inside tagged regions, including the nested buttons over the toolbar. The
  lens shows the base content refracted behind it and stays aligned while
  dragged or resized at integer and fractional scale.
- Outside regions the base grid and cards stay sharp.
- Toggling reduced transparency, high contrast or power saver removes blur and
  optics while keeping static tint/rim and layout.
- Toggling the overlay off draws the same UI on the base surface through the
  legacy path.
- With the material manager global absent, everything still renders and the
  calls no-op.
- On a v2-only server, the largest region uses the old single-rect path; a
  multi-region or nested result requires the v3 server changes above.

## Remaining work

- Implement the v3 server extension and subsurface backdrop composition in
  rcomp.
- Add the Meniscus adapter from `SurfaceRegion`/`SurfaceTag` to
  `CompositorRegion` in the Meniscus repository. It maps `SurfaceTag::as_str`
  to `CompositorTag` and forwards the list per layout change.
- If an application needs both base-layer and overlay-layer region hints at
  once, add an explicit layer parameter to the public setter. The current API
  follows the active effect layer.
- Cursor light is in compositor logical coordinates; mapping to window-local
  coordinates needs either client-side window placement knowledge or a server
  extension.
