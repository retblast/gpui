gpui: Add the `CursorLightSpace` enum and `Window::cursor_light_space`, and
surface the coordinate space of a compositor cursor light position.
`MaterialEvent::CursorLight` (meniscus v2, global) and
`MaterialEvent::SurfaceLocalCursorLight` (meniscus v5, surface-local) no longer
collapse into a single coordinate space. `cursor_light_position` still returns
the position and `cursor_light_space` reports whether it is global or
surface-local. `CursorLightLeave` clears the light in either space.