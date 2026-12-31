#![cfg_attr(target_family = "wasm", no_main)]

#[path = "example_support/fonts.rs"]
mod example_support;

use gpui::{
    App, Bounds, CompositorLayer, CompositorLayerSplit, CompositorRegion, Context, ElementId,
    MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, Render, Size, Window, WindowBounds,
    WindowOptions, compositor_layer, div, prelude::*, px, rgb, rgba, size,
};
use gpui_platform::application;

const MARGIN: f32 = 24.;
const TOOLBAR_HEIGHT: f32 = 64.;
const NESTED_HEIGHT: f32 = 40.;
const LENS_SIZE: f32 = 150.;

struct DemoLayout {
    toolbar: Bounds<Pixels>,
    nested: Vec<Bounds<Pixels>>,
    toggles: Vec<Bounds<Pixels>>,
    lens: Bounds<Pixels>,
}

struct CompositorRegionsDemo {
    reduced_transparency: bool,
    high_contrast: bool,
    power_saver: bool,
    overlay_enabled: bool,
    lens_center: Option<Point<Pixels>>,
    drag_offset: Option<Point<Pixels>>,
}

impl CompositorRegionsDemo {
    fn new(overlay_enabled: bool) -> Self {
        Self {
            reduced_transparency: false,
            high_contrast: false,
            power_saver: false,
            overlay_enabled,
            lens_center: None,
            drag_offset: None,
        }
    }

    fn blur_allowed(&self) -> bool {
        !(self.reduced_transparency || self.high_contrast || self.power_saver)
    }

    fn layout(window_size: Size<Pixels>, lens_center: Option<Point<Pixels>>) -> DemoLayout {
        let width = f32::from(window_size.width);
        let height = f32::from(window_size.height);
        let toolbar_width = (width - MARGIN * 2.).max(300.);
        let toolbar = Bounds::new(
            Point::new(px(MARGIN), px(MARGIN)),
            size(px(toolbar_width), px(TOOLBAR_HEIGHT)),
        );

        let nested_width = 124.;
        let nested_gap = 12.;
        let nested = (0..3)
            .map(|index| {
                Bounds::new(
                    Point::new(
                        px(MARGIN + 16. + index as f32 * (nested_width + nested_gap)),
                        px(MARGIN + 12.),
                    ),
                    size(px(nested_width), px(NESTED_HEIGHT)),
                )
            })
            .collect();

        let toggle_gap = 12.;
        let toggle_width = ((width - MARGIN * 2. - toggle_gap * 3.) / 4.).max(120.);
        let toggle_y = (height - MARGIN - 44.).max(MARGIN + TOOLBAR_HEIGHT + 24.);
        let toggles = (0..4)
            .map(|index| {
                Bounds::new(
                    Point::new(
                        px(MARGIN + index as f32 * (toggle_width + toggle_gap)),
                        px(toggle_y),
                    ),
                    size(px(toggle_width), px(44.)),
                )
            })
            .collect();

        let default_center = Point::new(px(width * 0.62), px(height * 0.56));
        let center = lens_center.unwrap_or(default_center);
        let half = LENS_SIZE / 2.;
        let min_x = MARGIN + half;
        let max_x = (width - MARGIN - half).max(min_x);
        let min_y = MARGIN + TOOLBAR_HEIGHT + half + 12.;
        let max_y = (toggle_y - 12. - half).max(min_y);
        let center = Point::new(
            px(f32::from(center.x).clamp(min_x, max_x)),
            px(f32::from(center.y).clamp(min_y, max_y)),
        );
        let lens = Bounds::new(
            Point::new(
                px(f32::from(center.x) - half),
                px(f32::from(center.y) - half),
            ),
            size(px(LENS_SIZE), px(LENS_SIZE)),
        );

        DemoLayout {
            toolbar,
            nested,
            toggles,
            lens,
        }
    }

    fn region(bounds: Bounds<Pixels>, radius: f32, tag: &str) -> CompositorRegion {
        CompositorRegion::new(
            f32::from(bounds.origin.x),
            f32::from(bounds.origin.y),
            f32::from(bounds.size.width),
            f32::from(bounds.size.height),
            radius,
            tag,
            ElementId::named_usize("compositor-demo", 0),
        )
    }

    fn base_content(
        &self,
        window_size: Size<Pixels>,
        cursor_light: Option<Point<Pixels>>,
    ) -> impl IntoElement {
        let width = f32::from(window_size.width);
        let height = f32::from(window_size.height);

        let vertical_lines = (1..12).map(|index| {
            let x = width * index as f32 / 12.;
            div()
                .absolute()
                .left(px(x))
                .top_0()
                .w(px(1.))
                .h_full()
                .bg(rgba(0x33527a99))
        });
        let horizontal_lines = (1..8).map(|index| {
            let y = height * index as f32 / 8.;
            div()
                .absolute()
                .left_0()
                .top(px(y))
                .w_full()
                .h(px(1.))
                .bg(rgba(0x33527a99))
        });

        let cards = [
            (0.06, 0.22, 0.22, 0.18, rgb(0xff7a45)),
            (0.31, 0.20, 0.14, 0.34, rgb(0x36c5f0)),
            (0.50, 0.34, 0.16, 0.18, rgb(0xe85d9c)),
            (0.70, 0.24, 0.23, 0.22, rgb(0x8dd35f)),
            (0.16, 0.58, 0.26, 0.20, rgb(0xffd166)),
            (0.48, 0.66, 0.28, 0.16, rgb(0x8b7cf6)),
        ];
        let cards = cards.into_iter().map(|(x, y, w, h, color)| {
            div()
                .absolute()
                .left(px(width * x))
                .top(px(height * y))
                .w(px(width * w))
                .h(px(height * h))
                .rounded(px(10.))
                .bg(color)
                .shadow_lg()
                .border_1()
                .border_color(rgba(0xffffff66))
        });

        let cursor_text = match cursor_light {
            Some(position) => format!(
                "cursor_light: {:.1}, {:.1}",
                f32::from(position.x),
                f32::from(position.y)
            ),
            None => "cursor_light: unavailable".to_string(),
        };

        div()
            .absolute()
            .size_full()
            .bg(rgb(0x0d1726))
            .children(vertical_lines)
            .children(horizontal_lines)
            .children(cards)
            .child(
                div()
                    .absolute()
                    .left(px(MARGIN))
                    .top(px(MARGIN + TOOLBAR_HEIGHT + 16.))
                    .text_xl()
                    .text_color(rgb(0xf1f7ff))
                    .child("BASE CONTENT LAYER — sharp grid, cards and text"),
            )
            .child(
                div()
                    .absolute()
                    .left(px(MARGIN))
                    .top(px(height * 0.48))
                    .text_sm()
                    .text_color(rgba(0xdbeafecc))
                    .child("Outside tagged regions stays sharp and unchanged."),
            )
            .child(
                div()
                    .absolute()
                    .right(px(MARGIN))
                    .top(px(height - MARGIN - 20.))
                    .text_xs()
                    .text_color(rgba(0xdbeafecc))
                    .child(cursor_text),
            )
    }

    fn overlay_ui(&self, layout: &DemoLayout, cx: &mut Context<Self>) -> impl IntoElement {
        let blur_allowed = self.blur_allowed();
        let panel_fill = if self.high_contrast {
            rgba(0x0a1220ff)
        } else if !blur_allowed {
            rgba(0x17253be6)
        } else {
            rgba(0x9acbff2e)
        };
        let panel_border = if self.high_contrast {
            rgb(0xffffffff)
        } else if !blur_allowed {
            rgba(0xcfe6ffff)
        } else {
            rgba(0xe6f6ffaa)
        };
        let nested_fill = if self.high_contrast {
            rgba(0x111c2eff)
        } else if !blur_allowed {
            rgba(0x223652f2)
        } else {
            rgba(0xc4e4ff33)
        };
        let nested_border = if self.high_contrast {
            rgb(0xffffffff)
        } else if !blur_allowed {
            rgba(0xe6f6ffff)
        } else {
            rgba(0xffffffb3)
        };
        let lens_border = if self.high_contrast {
            rgb(0xffffffff)
        } else if !blur_allowed {
            rgba(0xd8ecffff)
        } else {
            rgba(0xbfe8ffdd)
        };

        let toolbar = div()
            .absolute()
            .left(layout.toolbar.origin.x)
            .top(layout.toolbar.origin.y)
            .w(layout.toolbar.size.width)
            .h(layout.toolbar.size.height)
            .rounded(px(TOOLBAR_HEIGHT / 2.))
            .bg(panel_fill)
            .border_2()
            .border_color(panel_border)
            .text_color(rgb(0xf4f9ff))
            .child(
                div()
                    .absolute()
                    .left(px(20.))
                    .top_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .text_sm()
                    .child("GLASS CHROME"),
            )
            .child(
                div()
                    .absolute()
                    .right(px(22.))
                    .top_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .text_xs()
                    .text_color(rgba(0xdbeafecc))
                    .child(if blur_allowed {
                        "blur + bevel optics"
                    } else {
                        "static tint + rim fallback"
                    }),
            );

        let labels = ["Open", "Blur", "Refract"];
        let nested = layout.nested.iter().zip(labels).map(|(bounds, label)| {
            div()
                .absolute()
                .left(bounds.origin.x)
                .top(bounds.origin.y)
                .w(bounds.size.width)
                .h(bounds.size.height)
                .rounded(px(NESTED_HEIGHT / 2.))
                .bg(nested_fill)
                .border_2()
                .border_color(nested_border)
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .child(label)
        });

        let lens = div()
            .absolute()
            .left(layout.lens.origin.x)
            .top(layout.lens.origin.y)
            .w(layout.lens.size.width)
            .h(layout.lens.size.height)
            .rounded_full()
            .border_3()
            .border_color(lens_border)
            .flex()
            .items_center()
            .justify_center()
            .text_xs()
            .text_color(rgb(0xf4f9ff))
            .child("DRAG LENS");

        let toggle_labels = [
            format!(
                "Transparency: {}",
                if self.reduced_transparency {
                    "ON"
                } else {
                    "OFF"
                }
            ),
            format!(
                "Contrast: {}",
                if self.high_contrast { "ON" } else { "OFF" }
            ),
            format!("Power: {}", if self.power_saver { "ON" } else { "OFF" }),
            format!(
                "Overlay: {}",
                if self.overlay_enabled { "ON" } else { "OFF" }
            ),
        ];
        let toggles = layout
            .toggles
            .iter()
            .copied()
            .zip(toggle_labels)
            .enumerate()
            .map(|(index, (bounds, label))| {
                div()
                    .id(("compositor-toggle", index))
                    .absolute()
                    .left(bounds.origin.x)
                    .top(bounds.origin.y)
                    .w(bounds.size.width)
                    .h(bounds.size.height)
                    .rounded(px(22.))
                    .bg(nested_fill)
                    .border_2()
                    .border_color(nested_border)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .cursor_pointer()
                    .hover(|style| style.opacity(0.85))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        match index {
                            0 => this.reduced_transparency = !this.reduced_transparency,
                            1 => this.high_contrast = !this.high_contrast,
                            2 => this.power_saver = !this.power_saver,
                            _ => this.overlay_enabled = !this.overlay_enabled,
                        }
                        cx.notify();
                    }))
            });

        div()
            .absolute()
            .size_full()
            .child(toolbar)
            .children(nested)
            .child(lens)
            .children(toggles)
    }
}

impl Render for CompositorRegionsDemo {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let window_size = window.viewport_size();
        let layout = Self::layout(window_size, self.lens_center);
        let cursor_light = window.cursor_light_position();
        let split = if self.overlay_enabled {
            CompositorLayerSplit::OVERLAY
        } else {
            CompositorLayerSplit::default()
        };
        window.set_compositor_layer_split(split);

        let glass_tag = if self.blur_allowed() { "glass" } else { "none" };
        let button_tag = if self.blur_allowed() { "frost" } else { "none" };
        let mut regions = Vec::new();
        regions.push(Self::region(layout.toolbar, TOOLBAR_HEIGHT / 2., glass_tag));
        for bounds in &layout.nested {
            regions.push(Self::region(*bounds, NESTED_HEIGHT / 2., button_tag));
        }
        regions.push(Self::region(layout.lens, LENS_SIZE / 2., glass_tag));
        for bounds in &layout.toggles {
            regions.push(Self::region(*bounds, 22., button_tag));
        }
        window.set_compositor_regions(&regions);

        let overlay_layer = if self.overlay_enabled {
            CompositorLayer::Overlay
        } else {
            CompositorLayer::Base
        };

        div()
            .relative()
            .size_full()
            .child(self.base_content(window_size, cursor_light))
            .child(compositor_layer(
                overlay_layer,
                self.overlay_ui(&layout, cx),
            ))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, _| {
                    let layout = Self::layout(window.viewport_size(), this.lens_center);
                    if layout.lens.contains(&event.position) {
                        this.drag_offset = Some(event.position - layout.lens.center());
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                let Some(offset) = this.drag_offset else {
                    return;
                };
                this.lens_center = Some(event.position - offset);
                cx.notify();
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| {
                    this.drag_offset = None;
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| {
                    this.drag_offset = None;
                }),
            )
    }
}

fn run_example() {
    let overlay_enabled = !std::env::args().any(|arg| arg == "--no-overlay");
    application().run(move |cx: &mut App| {
        if !example_support::load_fonts(cx) {
            return;
        }
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(920.), px(620.)),
                    cx,
                ))),
                window_background: gpui::WindowBackgroundAppearance::Transparent,
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some("Compositor regions demo".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |_, cx| cx.new(|_| CompositorRegionsDemo::new(overlay_enabled)),
        )
        .detach_and_log_err(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        cx.activate(true);
    });
}

#[cfg(not(target_family = "wasm"))]
fn main() {
    run_example();
}

#[cfg(target_family = "wasm")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn start() {
    gpui_platform::web_init();
    run_example();
}
