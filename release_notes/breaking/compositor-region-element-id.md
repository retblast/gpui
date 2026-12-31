gpui: `CompositorRegion::new` and `CompositorRegion::new_v6` now require an `element_id` argument. The Linux Wayland backend derives the protocol `region_id` from this element id, so the id stays stable for the widget's lifetime across geometry changes, frame rebuilds, and batch reordering. Compositor per-region spring state, light anchor, and backdrop cache follow the widget instead of churning when paint order shifts. [Migrate compositor region constructors](#migration).

## Migration

Pass a stable `ElementId` as the final argument to `CompositorRegion::new` or `CompositorRegion::new_v6`. Use `ElementId::named_usize("widget-name", instance)` or another identifier that is unique per widget and constant for the widget's life.

```rust
// Before
CompositorRegion::new(x, y, width, height, radius, "glass")

// After
CompositorRegion::new(x, y, width, height, radius, "glass", ElementId::named_usize("glass-panel", 0))
```