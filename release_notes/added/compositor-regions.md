gpui, gpui_platform_linux: Add generic compositor region hints and an optional
base/overlay layer split. `Window::set_compositor_regions` forwards ordered
rounded regions with an opaque tag, `Window::set_compositor_layer_split` and
`compositor_layer` route overlay paint into a transparent child surface, and
`Window::cursor_light_position` exposes the compositor cursor light. The
Wayland backend binds `meniscus_material_manager_v1` version 3 when present,
falls back to the v2 single-rectangle request, and no-ops when the global is
absent.
