gpui, gpui_platform_linux: Add Meniscus v6 managed regions with
`clip_rect` and `z_order`. The Wayland backend binds the protocol through
version 6 and forwards clip rectangles and stacking elevations with
`add_managed_region_v6`, falling back to `add_managed_region`, `add_region`,
or the v2 single-rectangle request for older servers. Unchanged region
batches are not re-sent, and `set_compositor_regions` only requests a redraw
when a changed batch is set outside an active frame.
