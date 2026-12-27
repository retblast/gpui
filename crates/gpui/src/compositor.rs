//! Generic compositor region hints and layered backdrop support.
//!
//! Applications describe rounded regions of a window surface with an opaque
//! semantic tag. The compositor decides what the tag means. GPUI only forwards
//! the geometry and tag through a compositor protocol the platform
//! understands, and ignores the request when no supporting protocol is
//! available.
//!
//! The layer split is a separate, optional capability. It gives a window a
//! base surface for ordinary content and a transparent overlay surface above
//! it. The overlay normally passes pointer input through to the base surface.
//! The compositor can use the base surface as the backdrop for regions tagged
//! on the overlay.

use crate::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Pixels, SharedString, Size, Window,
};

/// Maximum number of regions a backend forwards for one surface.
///
/// Additional regions are dropped, preserving the order of the earlier ones.
/// Compositors should enforce the same limit.
pub const MAX_COMPOSITOR_REGIONS: usize = 64;

/// Opaque semantic key passed through to the compositor.
///
/// GPUI never interprets the string. Callers that target a specific compositor
/// extension define their own tag constants.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CompositorTag(SharedString);

impl CompositorTag {
    /// Creates a tag from a shared string.
    pub fn new(tag: impl Into<SharedString>) -> Self {
        Self(tag.into())
    }

    /// Returns the tag text.
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl From<&str> for CompositorTag {
    fn from(tag: &str) -> Self {
        Self(tag.into())
    }
}

impl From<String> for CompositorTag {
    fn from(tag: String) -> Self {
        Self(tag.into())
    }
}

impl From<SharedString> for CompositorTag {
    fn from(tag: SharedString) -> Self {
        Self(tag)
    }
}

impl AsRef<str> for CompositorTag {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl std::fmt::Display for CompositorTag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One rounded region in surface-local logical pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct CompositorRegion {
    /// Left edge in surface-local logical pixels.
    pub x: f32,
    /// Top edge in surface-local logical pixels.
    pub y: f32,
    /// Width in logical pixels.
    pub width: f32,
    /// Height in logical pixels.
    pub height: f32,
    /// Corner radius in logical pixels.
    pub radius: f32,
    /// Opaque semantic key interpreted by the compositor.
    pub tag: CompositorTag,
}

impl CompositorRegion {
    /// Creates a region. Use [`Self::clipped`] or
    /// [`normalize_compositor_regions`] before sending it to a compositor.
    pub fn new(
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        radius: f32,
        tag: impl Into<CompositorTag>,
    ) -> Self {
        Self {
            x,
            y,
            width,
            height,
            radius,
            tag: tag.into(),
        }
    }

    /// Clamps a region to a surface of `size` logical pixels and clamps the
    /// corner radius to half the shorter side.
    ///
    /// Returns `None` for non-finite values, empty extents, or a region that
    /// does not intersect the surface.
    pub fn clipped(self, size: Size<Pixels>) -> Option<Self> {
        let surface_width = f32::from(size.width);
        let surface_height = f32::from(size.height);
        if !self.x.is_finite()
            || !self.y.is_finite()
            || !self.width.is_finite()
            || !self.height.is_finite()
            || !surface_width.is_finite()
            || !surface_height.is_finite()
            || surface_width <= 0.
            || surface_height <= 0.
            || self.width <= 0.
            || self.height <= 0.
        {
            return None;
        }
        let left = self.x.max(0.);
        let top = self.y.max(0.);
        let right = (self.x + self.width).min(surface_width);
        let bottom = (self.y + self.height).min(surface_height);
        let width = right - left;
        let height = bottom - top;
        if width <= 0. || height <= 0. {
            return None;
        }
        let radius = if self.radius.is_finite() {
            self.radius.max(0.).min(width.min(height) / 2.)
        } else {
            0.
        };
        Some(Self {
            x: left,
            y: top,
            width,
            height,
            radius,
            tag: self.tag,
        })
    }
}

/// Validates, clips and bounds an ordered region list.
///
/// Invalid and empty regions are dropped. The radius is clamped to the shorter
/// side of the clipped region. The order of the remaining regions is
/// preserved, and at most [`MAX_COMPOSITOR_REGIONS`] entries are kept.
pub fn normalize_compositor_regions(
    regions: &[CompositorRegion],
    size: Size<Pixels>,
) -> Vec<CompositorRegion> {
    regions
        .iter()
        .filter_map(|region| region.clone().clipped(size))
        .take(MAX_COMPOSITOR_REGIONS)
        .collect()
}

/// A compositor layer within one GPUI window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CompositorLayer {
    /// Ordinary window content surface.
    #[default]
    Base,
    /// Transparent surface composited above [`Self::Base`].
    Overlay,
}

/// Configuration for the optional base/overlay layer split.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CompositorLayerSplit {
    /// Create and present the transparent overlay surface.
    pub enabled: bool,
    /// Let the overlay surface receive pointer input.
    ///
    /// The default is `false`: the overlay has an empty input region, so
    /// pointer input goes to the base surface. Keyboard focus always stays on
    /// the base toplevel surface.
    pub overlay_interactive: bool,
}

impl CompositorLayer {
    /// Stable index for per-layer storage, in declaration order.
    pub fn index(self) -> usize {
        match self {
            Self::Base => 0,
            Self::Overlay => 1,
        }
    }
}

impl CompositorLayerSplit {
    /// An enabled split with an input-transparent overlay.
    pub const OVERLAY: Self = Self {
        enabled: true,
        overlay_interactive: false,
    };

    /// An enabled split whose overlay receives pointer input.
    pub const INTERACTIVE_OVERLAY: Self = Self {
        enabled: true,
        overlay_interactive: true,
    };
}

/// Paints an element tree into the overlay compositor layer.
///
/// Layout, prepaint and event hit testing still happen in the window's normal
/// element tree. Only the painted primitives are redirected to the overlay
/// surface. Wrap an absolutely positioned subtree so it lines up with the base
/// layer.
pub fn compositor_layer(layer: CompositorLayer, child: impl IntoElement) -> CompositorLayerElement {
    CompositorLayerElement {
        layer,
        child: child.into_any_element(),
    }
}

/// Element wrapper created by [`compositor_layer`].
pub struct CompositorLayerElement {
    layer: CompositorLayer,
    child: AnyElement,
}

impl Element for CompositorLayerElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.child.prepaint_at(bounds.origin, window, cx);
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.paint_compositor_layer(self.layer, |window| {
            self.child.paint(window, cx);
        });
    }
}

impl From<CompositorLayerElement> for AnyElement {
    fn from(element: CompositorLayerElement) -> Self {
        element.into_any()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Context, Render, TestAppContext, div, point, prelude::*, px, size};

    #[test]
    fn test_compositor_region_clips_and_clamps() {
        let surface = size(px(64.), px(40.));
        let region = CompositorRegion::new(-4., 6., 80., 30., 15., "glass");
        assert_eq!(
            region.clipped(surface),
            Some(CompositorRegion::new(0., 6., 64., 30., 15., "glass"))
        );
        let square = CompositorRegion::new(0., 0., 20., 10., 99., "frost").clipped(surface);
        assert_eq!(square.map(|r| r.radius), Some(5.));
        assert_eq!(
            CompositorRegion::new(100., 0., 10., 10., 0., "glass").clipped(surface),
            None
        );
        assert_eq!(
            CompositorRegion::new(0., 0., 0., 10., 0., "glass").clipped(surface),
            None
        );
        assert_eq!(
            CompositorRegion::new(f32::NAN, 0., 10., 10., 0., "glass").clipped(surface),
            None
        );
    }

    #[test]
    fn test_normalize_compositor_regions_bounds_and_orders() {
        let surface = size(px(100.), px(80.));
        let regions = vec![
            CompositorRegion::new(10., 10., 20., 20., 99., "a"),
            CompositorRegion::new(-10., 0., 0., 10., 0., "empty"),
            CompositorRegion::new(80., 60., 40., 40., 10., "b"),
        ];
        assert_eq!(
            normalize_compositor_regions(&regions, surface),
            vec![
                CompositorRegion::new(10., 10., 20., 20., 10., "a"),
                CompositorRegion::new(80., 60., 20., 20., 10., "b"),
            ]
        );

        let many: Vec<_> = (0..MAX_COMPOSITOR_REGIONS + 5)
            .map(|i| CompositorRegion::new(0., 0., 10., 10., 0., format!("tag-{i}")))
            .collect();
        let normalized = normalize_compositor_regions(&many, surface);
        assert_eq!(normalized.len(), MAX_COMPOSITOR_REGIONS);
        assert_eq!(normalized[0].tag.as_str(), "tag-0");
        assert_eq!(
            normalized[MAX_COMPOSITOR_REGIONS - 1].tag.as_str(),
            format!("tag-{}", MAX_COMPOSITOR_REGIONS - 1)
        );
    }

    #[test]
    fn test_compositor_tag_conversions() {
        assert_eq!(CompositorTag::from("glass").as_str(), "glass");
        assert_eq!(CompositorTag::from("glass".to_string()).as_str(), "glass");
        assert_eq!(CompositorTag::new("glass").to_string(), "glass");
    }

    struct Empty;

    impl Render for Empty {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    #[gpui::test]
    fn test_compositor_regions_follow_layer_split(cx: &mut TestAppContext) {
        let window = cx.add_window(|_, _| Empty);
        let platform = cx.test_window(window.into());
        let region = CompositorRegion::new(4., 6., 80., 30., 15., "glass");

        window
            .update(cx, |_, window, _| {
                window.set_compositor_regions(std::slice::from_ref(&region));
            })
            .unwrap();
        assert_eq!(
            platform.compositor_regions(CompositorLayer::Base),
            vec![region.clone()]
        );
        assert!(
            platform
                .compositor_regions(CompositorLayer::Overlay)
                .is_empty()
        );

        window
            .update(cx, |_, window, _| {
                window.set_compositor_layer_split(CompositorLayerSplit::OVERLAY);
            })
            .unwrap();
        assert_eq!(
            platform.compositor_layer_split(),
            CompositorLayerSplit::OVERLAY
        );
        assert!(
            platform
                .compositor_regions(CompositorLayer::Base)
                .is_empty()
        );
        assert_eq!(
            platform.compositor_regions(CompositorLayer::Overlay),
            vec![region.clone()]
        );

        window
            .update(cx, |_, window, _| {
                window.set_compositor_layer_split(CompositorLayerSplit::default());
            })
            .unwrap();
        assert!(
            platform
                .compositor_regions(CompositorLayer::Overlay)
                .is_empty()
        );
        assert_eq!(
            platform.compositor_regions(CompositorLayer::Base),
            vec![region]
        );
    }

    struct LayerView;

    impl Render for LayerView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().bg(crate::red()).child(compositor_layer(
                CompositorLayer::Overlay,
                div().size_full().bg(crate::blue()),
            ))
        }
    }

    #[gpui::test]
    fn test_compositor_layer_paint_routes_to_overlay_scene(cx: &mut TestAppContext) {
        let window = cx.add_window(|_, _| LayerView);
        window
            .update(cx, |_, window, _| {
                assert_eq!(window.painted_quads().len(), 1);
                assert_eq!(window.painted_overlay_quads().len(), 1);
            })
            .unwrap();
    }

    #[gpui::test]
    fn test_cursor_light_updates_window_property(cx: &mut TestAppContext) {
        let window = cx.add_window(|_, _| Empty);
        let platform = cx.test_window(window.into());
        let light = Some(point(px(12.), px(34.)));
        platform.simulate_cursor_light(light);
        window
            .update(cx, |_, window, _| {
                assert_eq!(window.cursor_light_position(), light);
            })
            .unwrap();
        platform.simulate_cursor_light(None);
        window
            .update(cx, |_, window, _| {
                assert_eq!(window.cursor_light_position(), None);
            })
            .unwrap();
    }
}
