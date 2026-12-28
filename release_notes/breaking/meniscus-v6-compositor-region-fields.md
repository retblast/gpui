gpui: `CompositorRegion` gains public `clip_rect: Option<[f32; 4]>` and
`z_order: i32` fields. Construct regions with `CompositorRegion::new` (defaults
`clip_rect` to `None` and `z_order` to `0`) or `CompositorRegion::new_v6` to set
both explicitly. Code that constructs `CompositorRegion` with a struct literal
must add the two fields.
