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

## rcomp server implementation

The v3 server extension and subsurface composition are implemented in rcomp
commits `0a1186f` and subsequent fixes. The server:

- keeps `Hint { material, regions }` double-buffered through `Cacheable`, with
  `set_material`, `clear_regions` and `add_region` semantics matching the XML,
  a 64-region cap, per-region clipping and radius clamping;
- shares one Kawase scratch and one command encoder per output for all regions,
  with per-region radius, bevel optics and scissor bounds;
- gives nested regions the same raw blur source with stronger bevel optics,
  without a second blur, tint or saturation pass;
- gates blur and optics on reduced transparency, high contrast and power saver;
- composites `wl_subsurface` overlays above base content, includes the base
  surface in overlay blur sources, respects synchronized commits, and routes
  pointer input by subsurface input regions while keyboard focus stays on the
  root surface;
- publishes `cursor_light` in compositor-global logical coordinates to the
  focused client.

The Meniscus adapter is implemented in meniscus commit `8d34ca9`:
`ui/src/theme/compositor.rs` maps ordered `SurfaceRegion` lists to
`CompositorRegion`, applies preference fallback including high contrast, and
provides overlay-layer and cursor-light helpers. Meniscus crates pin GPUI
commit `dc69d453`.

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
- On a v2-only server, the largest region uses the old single-rect path.

## Remaining work

- If an application needs both base-layer and overlay-layer region hints at
  once, add an explicit layer parameter to the public setter. The current API
  follows the active effect layer.
- Cursor light is in compositor logical coordinates; mapping to window-local
  coordinates needs either client-side window placement knowledge or a server
  extension.
- rcomp PLAN tracks remaining hardware GPU timing, backdrop-region reuse and
  physical display acceptance gaps.
- Meniscus's full Nix build waits for the GPUI commit `dc69d453` to be pushed
  to `retblast/gpui`.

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
