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
    /// Stable widget identity used to derive the managed region id.
    ///
    /// The Linux Wayland backend derives the protocol `region_id` from this
    /// value. Using a stable element id keeps the id independent of batch
    /// order and geometry changes, so compositor per-region state follows
    /// the widget across layout changes.
    pub element_id: ElementId,
    /// Version 6 optional surface-local clip rectangle as
    /// `(clip_x, clip_y, clip_w, clip_h)`.
    ///
    /// `None` means no additional clip. A nonpositive width or height means
    /// the region is clipped only to the target surface, matching the
    /// protocol. GPUI intersects this rectangle with the region and the
    /// surface before forwarding it.
    pub clip_rect: Option<[f32; 4]>,
    /// Version 6 explicit stacking elevation. Higher values composite above
    /// lower values. The version 3/5 constructor defaults to 0.
    pub z_order: i32,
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
        element_id: impl Into<ElementId>,
    ) -> Self {
        Self {
            x,
            y,
            width,
            height,
            radius,
            tag: tag.into(),
            element_id: element_id.into(),
            clip_rect: None,
            z_order: 0,
        }
    }

    /// Creates a version 6 managed region with an optional clip rectangle and
    /// an explicit stacking elevation.
    pub fn new_v6(
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        radius: f32,
        tag: impl Into<CompositorTag>,
        clip_rect: Option<[f32; 4]>,
        z_order: i32,
        element_id: impl Into<ElementId>,
    ) -> Self {
        Self {
            x,
            y,
            width,
            height,
            radius,
            tag: tag.into(),
            element_id: element_id.into(),
            clip_rect,
            z_order,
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
        let clip = self
            .clip_rect
            .filter(|clip| clip.iter().all(|value| value.is_finite()));
        let [clip_x, clip_y, clip_w, clip_h] = clip.unwrap_or([0., 0., 0., 0.]);
        let output_clip_rect = if clip.is_some() { self.clip_rect } else { None };
        let has_clip = clip_w > 0. && clip_h > 0.;
        let left = if has_clip {
            self.x.max(clip_x)
        } else {
            self.x.max(0.)
        };
        let top = if has_clip {
            self.y.max(clip_y)
        } else {
            self.y.max(0.)
        };
        let right = if has_clip {
            (self.x + self.width)
                .min(clip_x + clip_w)
                .min(surface_width)
        } else {
            (self.x + self.width).min(surface_width)
        };
        let bottom = if has_clip {
            (self.y + self.height)
                .min(clip_y + clip_h)
                .min(surface_height)
        } else {
            (self.y + self.height).min(surface_height)
        };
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
            element_id: self.element_id,
            clip_rect: output_clip_rect,
            z_order: self.z_order,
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

/// A normalized compositor region batch for one layer and protocol version.
///
/// The Linux backend compares this together with the target `wl_surface` id.
/// A recreated overlay surface has a new object id even when the regions are
/// unchanged, so it still needs a fresh batch.
#[derive(Clone, Debug, PartialEq)]
pub struct CompositorRegionBatch {
    /// The layer the regions belong to.
    pub layer: CompositorLayer,
    /// The Meniscus protocol version used to encode the batch.
    pub version: u32,
    /// Normalized regions in protocol order.
    pub regions: Vec<CompositorRegion>,
}

impl CompositorRegionBatch {
    /// Returns `true` when `last` describes the same layer, protocol version
    /// and region batch, so the caller can skip redundant emissions.
    pub fn is_redundant(&self, last: Option<&Self>) -> bool {
        last.is_some_and(|last| last == self)
    }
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
        // Child shares this element's LayoutId, so prepaint uses its
        // layout bounds directly; prepaint_at would double-apply origin.
        let _ = bounds;
        self.child.prepaint(window, cx);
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
    use crate::{
        BackdropTone, Context, CursorLightSpace, PlatformWindow, Render, TestAppContext, div,
        point, prelude::*, px, size,
    };

    #[test]
    fn test_compositor_region_clips_and_clamps() {
        let surface = size(px(64.), px(40.));
        let region = CompositorRegion::new(-4., 6., 80., 30., 15., "glass", ElementId::Integer(0));
        assert_eq!(
            region.clipped(surface),
            Some(CompositorRegion::new(
                0.,
                6.,
                64.,
                30.,
                15.,
                "glass",
                ElementId::Integer(0)
            ))
        );
        let square = CompositorRegion::new(0., 0., 20., 10., 99., "frost", ElementId::Integer(0))
            .clipped(surface);
        assert_eq!(square.map(|r| r.radius), Some(5.));
        assert_eq!(
            CompositorRegion::new(100., 0., 10., 10., 0., "glass", ElementId::Integer(0))
                .clipped(surface),
            None
        );
        assert_eq!(
            CompositorRegion::new(0., 0., 0., 10., 0., "glass", ElementId::Integer(0))
                .clipped(surface),
            None
        );
        assert_eq!(
            CompositorRegion::new(f32::NAN, 0., 10., 10., 0., "glass", ElementId::Integer(0))
                .clipped(surface),
            None
        );
    }

    #[test]
    fn test_normalize_compositor_regions_bounds_and_orders() {
        let surface = size(px(100.), px(80.));
        let regions = vec![
            CompositorRegion::new(10., 10., 20., 20., 99., "a", ElementId::Integer(0)),
            CompositorRegion::new(-10., 0., 0., 10., 0., "empty", ElementId::Integer(0)),
            CompositorRegion::new(80., 60., 40., 40., 10., "b", ElementId::Integer(0)),
        ];
        assert_eq!(
            normalize_compositor_regions(&regions, surface),
            vec![
                CompositorRegion::new(10., 10., 20., 20., 10., "a", ElementId::Integer(0)),
                CompositorRegion::new(80., 60., 20., 20., 10., "b", ElementId::Integer(0)),
            ]
        );

        let many: Vec<_> = (0..MAX_COMPOSITOR_REGIONS + 5)
            .map(|i| {
                CompositorRegion::new(
                    0.,
                    0.,
                    10.,
                    10.,
                    0.,
                    format!("tag-{i}"),
                    ElementId::Integer(0),
                )
            })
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

    #[test]
    fn test_compositor_region_v6_clip_and_z_order_survive_normalization() {
        let surface = size(px(200.), px(100.));
        let region = CompositorRegion::new_v6(
            10.,
            10.,
            150.,
            150.,
            99.,
            "glass",
            Some([20., 20., 100., 100.]),
            7,
            ElementId::Integer(0),
        );
        let normalized = normalize_compositor_regions(&[region], surface);
        assert_eq!(normalized.len(), 1);
        let normalized = &normalized[0];
        assert_eq!(normalized.x, 20.);
        assert_eq!(normalized.y, 20.);
        assert_eq!(normalized.width, 100.);
        assert_eq!(normalized.height, 80.);
        assert_eq!(normalized.radius, 40.);
        assert_eq!(normalized.clip_rect, Some([20., 20., 100., 100.]));
        assert_eq!(normalized.z_order, 7);

        let no_clip = CompositorRegion::new_v6(
            0.,
            0.,
            10.,
            20.,
            4.,
            "frost",
            None,
            -3,
            ElementId::Integer(0),
        );
        let normalized = normalize_compositor_regions(&[no_clip], surface);
        assert_eq!(normalized[0].clip_rect, None);
        assert_eq!(normalized[0].z_order, -3);

        let surface_only = CompositorRegion::new_v6(
            10.,
            10.,
            150.,
            150.,
            0.,
            "glass",
            Some([50., 50., 0., 100.]),
            1,
            ElementId::Integer(0),
        );
        let normalized = normalize_compositor_regions(&[surface_only], surface);
        assert_eq!(normalized[0].x, 10.);
        assert_eq!(normalized[0].y, 10.);
        assert_eq!(normalized[0].width, 150.);
        assert_eq!(normalized[0].height, 90.);
        assert_eq!(normalized[0].clip_rect, Some([50., 50., 0., 100.]));
    }

    #[test]
    fn test_compositor_region_batch_unchanged_no_op() {
        let regions = vec![
            CompositorRegion::new_v6(
                1.,
                2.,
                3.,
                4.,
                5.,
                "glass",
                Some([0., 0., 10., 10.]),
                2,
                ElementId::Integer(0),
            ),
            CompositorRegion::new(6., 7., 8., 9., 1., "frost", ElementId::Integer(0)),
        ];
        let batch = CompositorRegionBatch {
            layer: CompositorLayer::Overlay,
            version: 6,
            regions: regions.clone(),
        };
        assert!(batch.is_redundant(Some(&batch)));
        assert!(!batch.is_redundant(None));

        let changed_clip = CompositorRegionBatch {
            regions: vec![
                CompositorRegion::new_v6(
                    1.,
                    2.,
                    3.,
                    4.,
                    5.,
                    "glass",
                    Some([1., 2., 10., 10.]),
                    2,
                    ElementId::Integer(0),
                ),
                regions[1].clone(),
            ],
            ..batch
        };
        assert!(!batch.is_redundant(Some(&changed_clip)));

        let changed_z_order = CompositorRegionBatch {
            regions: vec![
                CompositorRegion::new_v6(
                    1.,
                    2.,
                    3.,
                    4.,
                    5.,
                    "glass",
                    Some([0., 0., 10., 10.]),
                    3,
                    ElementId::Integer(0),
                ),
                regions[1].clone(),
            ],
            ..batch
        };
        assert!(!batch.is_redundant(Some(&changed_z_order)));

        let changed_layer = CompositorRegionBatch {
            layer: CompositorLayer::Base,
            ..batch.clone()
        };
        assert!(!batch.is_redundant(Some(&changed_layer)));

        let changed_version = CompositorRegionBatch {
            version: 5,
            ..batch.clone()
        };
        assert!(!batch.is_redundant(Some(&changed_version)));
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
        let region = CompositorRegion::new(4., 6., 80., 30., 15., "glass", ElementId::Integer(0));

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

    struct OffsetLayerView;

    impl Render for OffsetLayerView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .flex()
                .child(div().w(px(20.)).h(px(20.)))
                .child(compositor_layer(
                    CompositorLayer::Overlay,
                    div().w(px(10.)).h(px(10.)).bg(crate::blue()),
                ))
        }
    }

    #[gpui::test]
    fn test_compositor_layer_origin_not_doubled(cx: &mut TestAppContext) {
        let window = cx.add_window(|_, _| OffsetLayerView);
        window
            .update(cx, |_, window, _| {
                let quads = window.painted_overlay_quads();
                assert_eq!(quads.len(), 1);
                // Test window content origin is (20, 0); child sits at
                // origin + spacer width, not doubled by prepaint_at.
                assert_eq!(quads[0].bounds.origin.x, crate::ScaledPixels(40.));
                assert_eq!(quads[0].bounds.origin.y, crate::ScaledPixels(0.));
            })
            .unwrap();
    }

    #[gpui::test]
    fn test_cursor_light_space_is_not_collapsed(cx: &mut TestAppContext) {
        let window = cx.add_window(|_, _| Empty);
        let platform = cx.test_window(window.into());

        // Global (meniscus v2) cursor light is reported in global coordinates.
        platform.simulate_cursor_light(Some(point(px(12.), px(34.))), CursorLightSpace::Global);
        window
            .update(cx, |_, window, _| {
                assert_eq!(
                    window.cursor_light_position(),
                    Some(point(px(12.), px(34.)))
                );
                assert_eq!(window.cursor_light_space(), Some(CursorLightSpace::Global));
            })
            .unwrap();

        // A surface-local (meniscus v5) cursor light keeps its own space; it
        // must not silently be treated as global just because it shares the
        // window's single cursor light slot.
        platform.simulate_cursor_light(Some(point(px(5.), px(6.))), CursorLightSpace::SurfaceLocal);
        window
            .update(cx, |_, window, _| {
                assert_eq!(window.cursor_light_position(), Some(point(px(5.), px(6.))));
                assert_eq!(
                    window.cursor_light_space(),
                    Some(CursorLightSpace::SurfaceLocal)
                );
            })
            .unwrap();

        // CursorLightLeave clears the light regardless of space.
        platform.simulate_cursor_light(None, CursorLightSpace::SurfaceLocal);
        window
            .update(cx, |_, window, _| {
                assert_eq!(window.cursor_light_position(), None);
                assert_eq!(window.cursor_light_space(), None);
            })
            .unwrap();
    }

    #[gpui::test]
    fn test_backdrop_tone_stores_clamps_and_notifies(cx: &mut TestAppContext) {
        let window = cx.add_window(|_, _| Empty);
        let platform = cx.test_window(window.into());

        let notifications = std::rc::Rc::new(std::cell::Cell::new(0));
        let notifications_in_callback = notifications.clone();
        let _subscription = window
            .update(cx, |_, window, _| {
                window.observe_backdrop_tone(move |_, _| {
                    notifications_in_callback.set(notifications_in_callback.get() + 1);
                })
            })
            .unwrap();

        // Out-of-range values are clamped by the test platform.
        platform.simulate_backdrop_tone(BackdropTone {
            region_id: 7,
            luma: 2000,
            spread: 1500,
            hue: 400,
            chroma: 1200,
        });
        window
            .update(cx, |_, window, _| {
                assert_eq!(
                    window.backdrop_tone(7),
                    Some(BackdropTone {
                        region_id: 7,
                        luma: 1000,
                        spread: 1000,
                        hue: 359,
                        chroma: 1000,
                    })
                );
                assert_eq!(window.backdrop_tone(8), None);
            })
            .unwrap();
        assert_eq!(notifications.get(), 1);

        // A distinct tone for another region is stored and notified.
        platform.simulate_backdrop_tone(BackdropTone {
            region_id: 8,
            luma: 42,
            spread: 17,
            hue: 90,
            chroma: 0,
        });
        window
            .update(cx, |_, window, _| {
                assert_eq!(
                    window.backdrop_tone(8),
                    Some(BackdropTone {
                        region_id: 8,
                        luma: 42,
                        spread: 17,
                        hue: 0,
                        chroma: 0,
                    })
                );
                let mut tones = window.backdrop_tones();
                tones.sort_by_key(|tone| tone.region_id);
                assert_eq!(tones.len(), 2);
                assert_eq!(tones[0].region_id, 7);
                assert_eq!(tones[1].region_id, 8);
            })
            .unwrap();
        assert_eq!(notifications.get(), 2);
    }

    #[test]
    fn test_backdrop_tone_clamped_normalizes_hue_when_chroma_zero() {
        let clamped = BackdropTone {
            region_id: 1,
            luma: 500,
            spread: 100,
            hue: 240,
            chroma: 0,
        }
        .clamped();
        assert_eq!(clamped.hue, 0);
        assert_eq!(
            clamped,
            BackdropTone {
                region_id: 1,
                luma: 500,
                spread: 100,
                hue: 0,
                chroma: 0,
            }
        );
    }

    #[gpui::test]
    fn test_simulate_backdrop_tone_normalizes_hue_when_chroma_zero(cx: &mut TestAppContext) {
        let window = cx.add_window(|_, _| Empty);
        let platform = cx.test_window(window.into());

        platform.simulate_backdrop_tone(BackdropTone {
            region_id: 1,
            luma: 500,
            spread: 100,
            hue: 240,
            chroma: 0,
        });
        window
            .update(cx, |_, window, _| {
                assert_eq!(
                    window.backdrop_tone(1),
                    Some(BackdropTone {
                        region_id: 1,
                        luma: 500,
                        spread: 100,
                        hue: 0,
                        chroma: 0,
                    })
                );
            })
            .unwrap();
    }

    #[gpui::test]
    fn test_platform_backdrop_tones_returns_stored_entries(cx: &mut TestAppContext) {
        let window = cx.add_window(|_, _| Empty);
        let platform = cx.test_window(window.into());

        platform.simulate_backdrop_tone(BackdropTone {
            region_id: 1,
            luma: 500,
            spread: 100,
            hue: 240,
            chroma: 0,
        });
        platform.simulate_backdrop_tone(BackdropTone {
            region_id: 2,
            luma: 300,
            spread: 50,
            hue: 120,
            chroma: 400,
        });

        let mut tones = platform.backdrop_tones();
        tones.sort_by_key(|tone| tone.region_id);
        assert_eq!(
            tones,
            vec![
                BackdropTone {
                    region_id: 1,
                    luma: 500,
                    spread: 100,
                    hue: 0,
                    chroma: 0,
                },
                BackdropTone {
                    region_id: 2,
                    luma: 300,
                    spread: 50,
                    hue: 120,
                    chroma: 400,
                },
            ]
        );
    }
}
