gpui: Add `Window::request_active_animation_frame`. It requests an active
animation frame that bypasses the inactive frame interval, so an unfocused
window can keep animating at the full display refresh rate. Idle unfocused
windows without an active animation demand stay capped at
`inactive_frame_interval`, and the demand clears on the next idle frame. Call
it each frame while animating.