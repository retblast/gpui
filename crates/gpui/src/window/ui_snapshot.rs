//! A serde-serializable snapshot of a window's UI state.
//!
//! This module is a self-contained model for snapshotting GPUI UI: the
//! accessibility (semantic) tree, hitboxes, text runs, painted scene
//! primitives, and frame metadata. Every type serializes to and from JSON
//! with serde, so snapshots can be stored, compared, or streamed to dev
//! tools.
//!
//! The model depends only on `std`, `serde`, `serde_json`, and `crate` types.

use std::collections::{HashMap, HashSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::color::BackgroundTag;
use crate::{Bounds, Hsla, Pixels, Rgba, Scene};

/// Maximum number of quads recorded in a [`UiVisualSummary`].
///
/// Scenes can hold thousands of quads. Snapshots cap the recorded quad list
/// at this many entries while still reporting the total count, so JSON
/// output stays bounded.
pub(crate) const MAX_VISUAL_QUADS: usize = 500;

/// Maximum number of shadows, underlines, images, or native views recorded
/// in each list of a [`UiVisualSummary`] (images are capped across all sprite
/// kinds combined).
///
/// Scenes can hold thousands of these primitives. Snapshots cap each recorded
/// list at this many entries while still reporting the total count, so JSON
/// output stays bounded.
pub(crate) const MAX_VISUAL_PRIMITIVES: usize = 200;

/// Stable reference to a node in a UI snapshot, formatted as `e{index}`.
///
/// Comparable and hashable so it can serve as a key when diffing snapshots
/// or looking up hitboxes and text runs.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
pub struct UiNodeRef(
    /// The underlying string, formatted as `e{index}`.
    pub String,
);

impl UiNodeRef {
    /// Creates a reference for the node at `index`, formatted as `e{index}`.
    pub fn new(index: usize) -> Self {
        Self(format!("e{}", index))
    }
}

impl fmt::Display for UiNodeRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// How much detail a UI snapshot captures.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub enum UiSnapshotMode {
    /// Semantic accessibility information only: roles, labels, bounds.
    #[default]
    Semantic,
    /// Semantic information plus layout geometry and content masks.
    Layout,
    /// Everything: semantic nodes, hitboxes, text runs, and painted quads.
    Full,
}

/// Controls what goes into a [`UiSnapshot`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct UiSnapshotOptions {
    /// The level of detail to capture.
    pub mode: UiSnapshotMode,
    /// Whether hidden nodes (for example `display: none`) are included.
    pub include_hidden: bool,
}

/// Axis-aligned rectangle in physical pixel units, ready for serialization.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiRect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub width: f32,
    /// Height.
    pub height: f32,
}

impl UiRect {
    /// Converts GPUI's [`Bounds<Pixels>`](crate::Bounds) into a snapshot rect.
    pub fn from_bounds(bounds: Bounds<Pixels>) -> Self {
        Self {
            x: bounds.origin.x.0,
            y: bounds.origin.y.0,
            width: bounds.size.width.0,
            height: bounds.size.height.0,
        }
    }

    /// Converts GPUI's [`Bounds<ScaledPixels>`](crate::Bounds) into a snapshot
    /// rect in logical pixels by dividing each value by `scale_factor`.
    ///
    /// A non-finite or non-positive `scale_factor` leaves the values unchanged.
    pub fn from_scaled_pixels(bounds: Bounds<crate::ScaledPixels>, scale_factor: f32) -> Self {
        let inv = if scale_factor.is_finite() && scale_factor > 0.0 {
            1.0 / scale_factor
        } else {
            1.0
        };
        Self {
            x: bounds.origin.x.0 * inv,
            y: bounds.origin.y.0 * inv,
            width: bounds.size.width.0 * inv,
            height: bounds.size.height.0 * inv,
        }
    }

    /// Center point as `(x, y)`.
    pub fn center(&self) -> (f32, f32) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    /// True when the rectangle has no area.
    pub fn is_empty(&self) -> bool {
        self.width <= 0.0 || self.height <= 0.0
    }

    /// True when `(x, y)` lies inside the rectangle, edges included.
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.x + self.width && y >= self.y && y <= self.y + self.height
    }

    /// The overlapping rectangle, or `None` when the rectangles do not
    /// overlap with positive area.
    pub fn intersect(&self, other: &Self) -> Option<Self> {
        let left = self.x.max(other.x);
        let top = self.y.max(other.y);
        let right = (self.x + self.width).min(other.x + other.width);
        let bottom = (self.y + self.height).min(other.y + other.height);
        if right <= left || bottom <= top {
            return None;
        }
        Some(Self {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        })
    }

    /// True when any edge of `self` extends outside `mask` by more than
    /// 0.5px.
    pub fn is_clipped_by(&self, mask: &Self) -> bool {
        self.x < mask.x - 0.5
            || self.y < mask.y - 0.5
            || self.x + self.width > mask.x + mask.width + 0.5
            || self.y + self.height > mask.y + mask.height + 0.5
    }

    /// True when `self` is non-empty and overlaps `mask`.
    pub fn is_visible_in(&self, mask: &Self) -> bool {
        !self.is_empty() && self.intersect(mask).is_some()
    }
}

/// A color captured as HSLA components plus a lowercase `#rrggbbaa` string.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiColor {
    /// Hue, in a range from 0 to 1.
    pub h: f32,
    /// Saturation, in a range from 0 to 1.
    pub s: f32,
    /// Lightness, in a range from 0 to 1.
    pub l: f32,
    /// Alpha, in a range from 0 to 1.
    pub a: f32,
    /// Lowercase `#rrggbbaa` hex string.
    pub rgba: String,
}

impl UiColor {
    /// Converts `hsla` via [`Hsla::to_rgb`](crate::Hsla::to_rgb) into this
    /// snapshot color, computing the lowercase `#rrggbbaa` string.
    pub fn from_hsla(hsla: Hsla) -> Self {
        let Rgba { r, g, b, a } = hsla.to_rgb();
        let to_byte = |channel: f32| (channel.clamp(0.0, 1.0) * 255.0).round() as u8;
        Self {
            h: hsla.h,
            s: hsla.s,
            l: hsla.l,
            a: hsla.a,
            rgba: format!(
                "#{:02x}{:02x}{:02x}{:02x}",
                to_byte(r),
                to_byte(g),
                to_byte(b),
                to_byte(a)
            ),
        }
    }
}

/// Meta information about the frame a snapshot was taken from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiFrameMeta {
    /// Frame number from the window's frame clock.
    pub frame_number: u64,
    /// Window title at snapshot time, if any.
    pub window_title: Option<String>,
    /// Viewport width in physical pixels.
    pub viewport_width: f32,
    /// Viewport height in physical pixels.
    pub viewport_height: f32,
    /// Window scale factor.
    pub scale_factor: f32,
    /// Currently focused node, if any.
    pub focused_ref: Option<UiNodeRef>,
    /// Active descendant node, if any.
    pub active_descendant_ref: Option<UiNodeRef>,
    /// Number of tab stops.
    pub tab_stop_count: usize,
    /// Number of semantic nodes.
    pub node_count: usize,
    /// Number of visible hitboxes and text runs that could not be mapped to a
    /// semantic node.
    pub missing_semantic_count: usize,
}

/// One node from the semantic (accessibility) tree of a window.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiSemanticNode {
    /// Stable reference to this node.
    pub node_ref: UiNodeRef,
    /// AccessKit node identifier.
    pub accesskit_id: String,
    /// Parent node reference, if any.
    pub parent: Option<UiNodeRef>,
    /// Child node references, in tree order.
    pub children: Vec<UiNodeRef>,
    /// Accessibility role, e.g. `button` or `text`.
    pub role: String,
    /// Human-readable label, if any.
    pub label: Option<String>,
    /// Description, if any.
    pub description: Option<String>,
    /// Current value, if any.
    pub value: Option<String>,
    /// Placeholder text, if any.
    pub placeholder: Option<String>,
    /// Tooltip, if any.
    pub tooltip: Option<String>,
    /// Painted bounds, if known.
    pub bounds: Option<UiRect>,
    /// Whether this node has keyboard focus.
    pub is_focused: bool,
    /// Whether this node is reachable by tabbing.
    pub is_tab_stop: bool,
    /// Selected state, if applicable.
    pub selected: Option<bool>,
    /// Expanded state, if applicable.
    pub expanded: Option<bool>,
    /// Toggled state, if applicable.
    pub toggled: Option<String>,
    /// Numeric value, if applicable.
    pub numeric_value: Option<f64>,
    /// Supported accessibility actions.
    pub supported_actions: Vec<String>,
    /// View identifier, if any.
    pub view: Option<String>,
    /// Element identifier, if any.
    pub element_id: Option<String>,
    /// Source location, if available.
    pub source_location: Option<String>,
    /// Whether this node was synthesized by snapshot tooling.
    pub synthetic: bool,
}

/// Hitbox information for a semantic node.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiHitboxInfo {
    /// Reference to the semantic node this hitbox belongs to.
    pub node_ref: UiNodeRef,
    /// Unique identifier for the hitbox.
    pub hitbox_id: u64,
    /// Painted bounds of the hitbox.
    pub bounds: UiRect,
    /// Region that can contain content, used for clipping checks.
    pub content_mask: UiRect,
    /// True when the hitbox is outside the visible region.
    pub is_clipped: bool,
    /// True when the hitbox is visible to the user.
    pub is_visible: bool,
    /// Interaction behavior, e.g. `press`.
    pub behavior: String,
    /// True when the node is reachable by tabbing.
    pub is_tab_stop: bool,
    /// Reference to the semantic node that owns this hitbox, if any.
    pub owner_ref: Option<UiNodeRef>,
    /// True when a later hitbox in paint order blocks the mouse at this
    /// hitbox's center.
    pub is_occluded: bool,
}

/// One run of painted text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiTextRunInfo {
    /// Reference to the semantic node this text belongs to.
    pub node_ref: UiNodeRef,
    /// The run's text content.
    pub text: String,
    /// Painted bounds of the text run.
    pub bounds: UiRect,
    /// Region that can contain content.
    pub content_mask: UiRect,
    /// True when the run is outside the visible region.
    pub is_clipped: bool,
    /// Font size in physical pixels.
    pub font_size: f32,
    /// Text color.
    pub color: UiColor,
    /// True when the run was cut off before its end.
    pub truncated: bool,
    /// Reference to the semantic node that owns this text run, if any.
    pub owner_ref: Option<UiNodeRef>,
}

/// One painted quad from the scene.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiQuadInfo {
    /// Painted bounds of the quad.
    pub bounds: UiRect,
    /// Solid background color, if any.
    pub background: Option<UiColor>,
    /// Border color, if any.
    pub border_color: Option<UiColor>,
    /// Width of the top border edge in physical pixels.
    pub border_width: f32,
    /// Radius of the top-left corner in physical pixels.
    pub corner_radius: f32,
    /// Background kind: `solid`, `linear_gradient`, `pattern_slash`, or
    /// `checkerboard`.
    pub background_kind: String,
}

/// A painted shadow from the scene.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiShadowInfo {
    /// Painted bounds of the shadow.
    pub bounds: UiRect,
    /// Shadow color.
    pub color: UiColor,
    /// Blur radius in physical pixels.
    pub blur_radius: f32,
    /// Corner radius of the top-left corner in physical pixels.
    pub corner_radius: f32,
    /// True when the shadow is inset inside the element rather than outset.
    pub inset: bool,
}

/// A painted underline from the scene.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiUnderlineInfo {
    /// Painted bounds of the underline.
    pub bounds: UiRect,
    /// Underline color.
    pub color: UiColor,
    /// Thickness in physical pixels.
    pub thickness: f32,
    /// True when the underline is wavy.
    pub wavy: bool,
}

/// A painted image sprite from the scene.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiImageInfo {
    /// Painted bounds of the image.
    pub bounds: UiRect,
    /// Sprite kind: `monochrome`, `subpixel`, or `polychrome`.
    pub kind: String,
}

/// A painted native view from the scene.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiNativeViewInfo {
    /// The view's identifier.
    pub id: String,
    /// Painted bounds of the view.
    pub bounds: UiRect,
}

/// Summary of a painted scene's primitives.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiVisualSummary {
    /// Total number of quads in the scene.
    pub quad_count: usize,
    /// Total number of shadows in the scene.
    pub shadow_count: usize,
    /// Total number of paths in the scene.
    pub path_count: usize,
    /// Total number of underlines in the scene.
    pub underline_count: usize,
    /// Total number of monochrome sprites.
    pub monochrome_sprite_count: usize,
    /// Total number of subpixel sprites.
    pub subpixel_sprite_count: usize,
    /// Total number of polychrome sprites.
    pub polychrome_sprite_count: usize,
    /// Total number of surfaces.
    pub surface_count: usize,
    /// Total number of native views.
    pub native_view_count: usize,
    /// Up to [`MAX_VISUAL_PRIMITIVES`] shadows from the scene.
    pub shadows: Vec<UiShadowInfo>,
    /// Up to [`MAX_VISUAL_PRIMITIVES`] underlines from the scene.
    pub underlines: Vec<UiUnderlineInfo>,
    /// Up to [`MAX_VISUAL_PRIMITIVES`] images from the scene.
    pub images: Vec<UiImageInfo>,
    /// Up to [`MAX_VISUAL_PRIMITIVES`] native views from the scene.
    pub native_views: Vec<UiNativeViewInfo>,
    /// Up to [`MAX_VISUAL_QUADS`] quads from the scene.
    pub quads: Vec<UiQuadInfo>,
}

/// A complete UI snapshot at one frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiSnapshot {
    /// Level of detail captured in the snapshot.
    pub mode: UiSnapshotMode,
    /// Metadata about the frame the snapshot was taken from.
    pub frame: UiFrameMeta,
    /// The accessibility tree nodes.
    pub semantic_nodes: Vec<UiSemanticNode>,
    /// Hitbox information for each node.
    pub hitboxes: Vec<UiHitboxInfo>,
    /// Painted text runs.
    pub text_runs: Vec<UiTextRunInfo>,
    /// Painted scene summary, when captured.
    pub visuals: Option<UiVisualSummary>,
}

impl UiSnapshot {
    /// Pretty-printed JSON.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("UiSnapshot serialization is infallible")
    }

    /// Compact JSON.
    pub fn to_json_compact(&self) -> String {
        serde_json::to_string(self).expect("UiSnapshot serialization is infallible")
    }

    /// Finds the semantic node with `node_ref`, if any.
    pub fn find_node(&self, node_ref: &UiNodeRef) -> Option<&UiSemanticNode> {
        self.semantic_nodes
            .iter()
            .find(|node| &node.node_ref == node_ref)
    }

    /// Finds the first semantic node whose label contains `query`,
    /// case-insensitively.
    pub fn find_node_by_label(&self, query: &str) -> Option<&UiSemanticNode> {
        let query = query.to_lowercase();
        self.semantic_nodes.iter().find(|node| {
            node.label
                .as_deref()
                .map_or(false, |label| label.to_lowercase().contains(&query))
        })
    }

    /// Finds the hitbox for `node_ref`, if any.
    pub fn find_hitbox(&self, node_ref: &UiNodeRef) -> Option<&UiHitboxInfo> {
        self.hitboxes
            .iter()
            .find(|hitbox| &hitbox.node_ref == node_ref)
    }

    /// Finds the first text run whose content contains `query`,
    /// case-insensitively.
    pub fn find_text_by_content(&self, query: &str) -> Option<&UiTextRunInfo> {
        let query = query.to_lowercase();
        self.text_runs
            .iter()
            .find(|run| run.text.to_lowercase().contains(&query))
    }

    /// Center point for `node_ref`, checking semantic node bounds first,
    /// then hitbox bounds, then text run bounds.
    pub fn target_center(&self, node_ref: &UiNodeRef) -> Option<(f32, f32)> {
        if let Some(node) = self.find_node(node_ref) {
            if let Some(bounds) = &node.bounds {
                return Some(bounds.center());
            }
        }
        if let Some(hitbox) = self.find_hitbox(node_ref) {
            return hitbox
                .bounds
                .intersect(&hitbox.content_mask)
                .map(|rect| rect.center());
        }
        self.text_runs
            .iter()
            .find(|run| &run.node_ref == node_ref)
            .and_then(|run| run.bounds.intersect(&run.content_mask))
            .map(|rect| rect.center())
    }

    /// Computes what changed between `previous` and `self`. Nodes are
    /// matched by [`UiNodeRef`]; text runs by content.
    pub fn diff(&self, previous: &UiSnapshot) -> UiSnapshotDiff {
        // Key semantic nodes by their stable accesskit_id, falling back to the
        // ephemeral node_ref only when accesskit_id is empty.
        let node_key = |node: &UiSemanticNode| -> String {
            if node.accesskit_id.is_empty() {
                node.node_ref.0.clone()
            } else {
                node.accesskit_id.clone()
            }
        };

        let self_keys: HashSet<String> = self.semantic_nodes.iter().map(node_key).collect();
        let previous_by_key: HashMap<String, &UiSemanticNode> = previous
            .semantic_nodes
            .iter()
            .map(|node| (node_key(node), node))
            .collect();

        let mut added_nodes = Vec::new();
        let mut removed_nodes = Vec::new();
        let mut changed_nodes = Vec::new();

        for node in &self.semantic_nodes {
            let key = node_key(node);
            // UiNodeSummary.key / UiNodeChange.key use the matched node's
            // node_ref.0 (or accesskit_id when node_ref is unavailable).
            let report_key = if node.accesskit_id.is_empty() {
                node.node_ref.0.clone()
            } else {
                node.accesskit_id.clone()
            };
            match previous_by_key.get(&key) {
                None => added_nodes.push(UiNodeSummary {
                    key: report_key,
                    role: node.role.clone(),
                    label: node.label.clone(),
                    value: node.value.clone(),
                }),
                Some(previous_node) => {
                    if node.label != previous_node.label
                        || node.value != previous_node.value
                        || node.bounds != previous_node.bounds
                        || node.selected != previous_node.selected
                        || node.expanded != previous_node.expanded
                        || node.toggled != previous_node.toggled
                    {
                        changed_nodes.push(UiNodeChange {
                            key: report_key,
                            role: node.role.clone(),
                            old_label: previous_node.label.clone(),
                            new_label: node.label.clone(),
                            old_value: previous_node.value.clone(),
                            new_value: node.value.clone(),
                            old_bounds: previous_node.bounds.clone(),
                            new_bounds: node.bounds.clone(),
                        });
                    }
                }
            }
        }
        for node in &previous.semantic_nodes {
            if !self_keys.contains(&node_key(node)) {
                let report_key = if node.accesskit_id.is_empty() {
                    node.node_ref.0.clone()
                } else {
                    node.accesskit_id.clone()
                };
                removed_nodes.push(UiNodeSummary {
                    key: report_key,
                    role: node.role.clone(),
                    label: node.label.clone(),
                    value: node.value.clone(),
                });
            }
        }

        let previous_text: HashSet<&str> = previous
            .text_runs
            .iter()
            .map(|run| run.text.as_str())
            .collect();
        let self_text: HashSet<&str> = self.text_runs.iter().map(|run| run.text.as_str()).collect();
        let mut seen_added: HashSet<&str> = HashSet::new();
        let mut added_text = Vec::new();
        for run in &self.text_runs {
            if !previous_text.contains(run.text.as_str()) && seen_added.insert(run.text.as_str()) {
                added_text.push(run.text.clone());
            }
        }
        let mut seen_removed: HashSet<&str> = HashSet::new();
        let mut removed_text = Vec::new();
        for run in &previous.text_runs {
            if !self_text.contains(run.text.as_str()) && seen_removed.insert(run.text.as_str()) {
                removed_text.push(run.text.clone());
            }
        }

        let resolve_focus = |snapshot: &UiSnapshot, r: &UiNodeRef| -> String {
            snapshot
                .semantic_nodes
                .iter()
                .find(|n| &n.node_ref == r)
                .map(|n| {
                    if n.accesskit_id.is_empty() {
                        n.node_ref.0.clone()
                    } else {
                        n.accesskit_id.clone()
                    }
                })
                .unwrap_or_else(|| r.0.clone())
        };
        let previous_focus = previous
            .frame
            .focused_ref
            .as_ref()
            .map(|r| resolve_focus(previous, r));
        let self_focus = self
            .frame
            .focused_ref
            .as_ref()
            .map(|r| resolve_focus(self, r));
        let focus_changed = if previous_focus != self_focus {
            Some((previous_focus, self_focus))
        } else {
            None
        };

        UiSnapshotDiff {
            frame_from: previous.frame.frame_number,
            frame_to: self.frame.frame_number,
            focus_changed,
            added_nodes,
            removed_nodes,
            changed_nodes,
            added_text,
            removed_text,
        }
    }
}

/// Lightweight summary of a semantic node, used by diffs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiNodeSummary {
    /// Node reference string, e.g. `e0`.
    pub key: String,
    /// Accessibility role.
    pub role: String,
    /// Node label, if any.
    pub label: Option<String>,
    /// Current value, if any.
    pub value: Option<String>,
}

/// Change to one semantic node between two snapshots.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiNodeChange {
    /// Node reference string, e.g. `e0`.
    pub key: String,
    /// Accessibility role.
    pub role: String,
    /// Previous label, if any.
    pub old_label: Option<String>,
    /// New label, if any.
    pub new_label: Option<String>,
    /// Previous value, if any.
    pub old_value: Option<String>,
    /// New value, if any.
    pub new_value: Option<String>,
    /// Previous bounds, if any.
    pub old_bounds: Option<UiRect>,
    /// New bounds, if any.
    pub new_bounds: Option<UiRect>,
}

/// Difference between two UI snapshots.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiSnapshotDiff {
    /// Frame number of the earlier snapshot.
    pub frame_from: u64,
    /// Frame number of the later snapshot.
    pub frame_to: u64,
    /// Previous and new focused node references, if focus changed.
    pub focus_changed: Option<(Option<String>, Option<String>)>,
    /// Nodes present only in the later snapshot.
    pub added_nodes: Vec<UiNodeSummary>,
    /// Nodes present only in the earlier snapshot.
    pub removed_nodes: Vec<UiNodeSummary>,
    /// Nodes present in both snapshots with changes.
    pub changed_nodes: Vec<UiNodeChange>,
    /// Text runs present only in the later snapshot.
    pub added_text: Vec<String>,
    /// Text runs present only in the earlier snapshot.
    pub removed_text: Vec<String>,
}

impl UiSnapshotDiff {
    /// True when nothing changed.
    pub fn is_empty(&self) -> bool {
        self.focus_changed.is_none()
            && self.added_nodes.is_empty()
            && self.removed_nodes.is_empty()
            && self.changed_nodes.is_empty()
            && self.added_text.is_empty()
            && self.removed_text.is_empty()
    }

    /// Pretty-printed JSON.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("UiSnapshotDiff serialization is infallible")
    }
}

/// Builds a [`UiVisualSummary`] by inspecting `scene`'s primitive counts and
/// converting up to [`MAX_VISUAL_QUADS`] quads (and up to
/// [`MAX_VISUAL_PRIMITIVES`] shadows, underlines, images, and native views)
/// into snapshot data.
///
/// Only [`BackgroundTag::Solid`] quads produce a `background` color;
/// gradient and pattern backgrounds are reported as `None`. Border width and
/// corner radius are taken from the top edge and top-left corner
/// respectively.
pub(crate) fn visual_summary_from_scene(scene: &Scene, scale_factor: f32) -> UiVisualSummary {
    let inv = if scale_factor.is_finite() && scale_factor > 0.0 {
        1.0 / scale_factor
    } else {
        1.0
    };
    let mut quads = Vec::with_capacity(scene.quads.len().min(MAX_VISUAL_QUADS));
    for quad in scene.quads.iter().take(MAX_VISUAL_QUADS) {
        let background_kind = match quad.background.tag {
            BackgroundTag::Solid => "solid",
            BackgroundTag::LinearGradient => "linear_gradient",
            BackgroundTag::PatternSlash => "pattern_slash",
            BackgroundTag::Checkerboard => "checkerboard",
            BackgroundTag::RadialLight => "radial_light",
        }
        .to_string();
        let background = match quad.background.tag {
            BackgroundTag::Solid => Some(UiColor::from_hsla(quad.background.solid)),
            _ => None,
        };
        quads.push(UiQuadInfo {
            bounds: UiRect::from_scaled_pixels(quad.bounds, scale_factor),
            background,
            border_color: Some(UiColor::from_hsla(quad.border_color)),
            border_width: quad.border_widths.top.0 * inv,
            corner_radius: quad.corner_radii.top_left.0 * inv,
            background_kind,
        });
    }

    let mut shadows = Vec::with_capacity(scene.shadows.len().min(MAX_VISUAL_PRIMITIVES));
    for shadow in scene.shadows.iter().take(MAX_VISUAL_PRIMITIVES) {
        shadows.push(UiShadowInfo {
            bounds: UiRect::from_scaled_pixels(shadow.bounds, scale_factor),
            color: UiColor::from_hsla(shadow.color),
            blur_radius: shadow.blur_radius.0 * inv,
            corner_radius: shadow.corner_radii.top_left.0 * inv,
            inset: shadow.inset.as_bool(),
        });
    }

    let mut underlines = Vec::with_capacity(scene.underlines.len().min(MAX_VISUAL_PRIMITIVES));
    for underline in scene.underlines.iter().take(MAX_VISUAL_PRIMITIVES) {
        underlines.push(UiUnderlineInfo {
            bounds: UiRect::from_scaled_pixels(underline.bounds, scale_factor),
            color: UiColor::from_hsla(underline.color),
            thickness: underline.thickness.0 * inv,
            wavy: underline.wavy.as_bool(),
        });
    }

    let mut images = Vec::new();
    let mut image_remaining = MAX_VISUAL_PRIMITIVES;
    for sprite in scene.monochrome_sprites.iter() {
        if image_remaining == 0 {
            break;
        }
        images.push(UiImageInfo {
            bounds: UiRect::from_scaled_pixels(sprite.bounds, scale_factor),
            kind: "monochrome".to_string(),
        });
        image_remaining -= 1;
    }
    for sprite in scene.subpixel_sprites.iter() {
        if image_remaining == 0 {
            break;
        }
        images.push(UiImageInfo {
            bounds: UiRect::from_scaled_pixels(sprite.bounds, scale_factor),
            kind: "subpixel".to_string(),
        });
        image_remaining -= 1;
    }
    for sprite in scene.polychrome_sprites.iter() {
        if image_remaining == 0 {
            break;
        }
        images.push(UiImageInfo {
            bounds: UiRect::from_scaled_pixels(sprite.bounds, scale_factor),
            kind: "polychrome".to_string(),
        });
        image_remaining -= 1;
    }

    let mut native_views = Vec::with_capacity(scene.native_views.len().min(MAX_VISUAL_PRIMITIVES));
    for native_view in scene.native_views.iter().take(MAX_VISUAL_PRIMITIVES) {
        native_views.push(UiNativeViewInfo {
            id: native_view.id.as_u64().to_string(),
            bounds: UiRect::from_scaled_pixels(native_view.bounds, scale_factor),
        });
    }

    UiVisualSummary {
        quad_count: scene.quads.len(),
        shadow_count: scene.shadows.len(),
        path_count: scene.paths.len(),
        underline_count: scene.underlines.len(),
        monochrome_sprite_count: scene.monochrome_sprites.len(),
        subpixel_sprite_count: scene.subpixel_sprites.len(),
        polychrome_sprite_count: scene.polychrome_sprites.len(),
        surface_count: scene.surfaces.len(),
        native_view_count: scene.native_views.len(),
        shadows,
        underlines,
        images,
        native_views,
        quads,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Point, ScaledPixels, Size};

    #[test]
    fn uirect_clipping_and_visibility() {
        let rect = UiRect {
            x: 10.0,
            y: 10.0,
            width: 100.0,
            height: 50.0,
        };
        assert!(!rect.is_empty());
        assert_eq!(rect.center(), (60.0, 35.0));
        assert!(rect.contains(10.0, 10.0));
        assert!(rect.contains(110.0, 60.0));
        assert!(!rect.contains(9.0, 10.0));

        let inside = UiRect {
            x: 20.0,
            y: 20.0,
            width: 10.0,
            height: 10.0,
        };
        assert!(!inside.is_clipped_by(&rect));
        assert!(inside.is_visible_in(&rect));

        let mut overflow = inside;
        overflow.x = rect.x - 1.0;
        assert!(overflow.is_clipped_by(&rect));
        assert!(overflow.is_visible_in(&rect));

        let just_inside = UiRect {
            x: rect.x - 0.4,
            y: rect.y,
            width: 10.0,
            height: 10.0,
        };
        assert!(!just_inside.is_clipped_by(&rect));
        assert!(just_inside.is_visible_in(&rect));

        let far_away = UiRect {
            x: 1000.0,
            y: 1000.0,
            width: 10.0,
            height: 10.0,
        };
        assert!(!far_away.is_visible_in(&rect));
        assert!(far_away.intersect(&rect).is_none());

        let empty = UiRect {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        };
        assert!(empty.is_empty());
        assert!(!empty.is_visible_in(&rect));
    }

    #[test]
    fn uirect_from_bounds() {
        let bounds = Bounds {
            origin: Point {
                x: Pixels(3.0),
                y: Pixels(7.0),
            },
            size: Size {
                width: Pixels(11.0),
                height: Pixels(13.0),
            },
        };
        let rect = UiRect::from_bounds(bounds);
        assert_eq!(rect.x, 3.0);
        assert_eq!(rect.y, 7.0);
        assert_eq!(rect.width, 11.0);
        assert_eq!(rect.height, 13.0);
    }

    #[test]
    fn uicolor_hex_conversion() {
        let red = UiColor::from_hsla(Hsla {
            h: 0.0,
            s: 1.0,
            l: 0.5,
            a: 1.0,
        });
        assert_eq!(red.rgba, "#ff0000ff");
        assert_eq!((red.h, red.s, red.l, red.a), (0.0, 1.0, 0.5, 1.0));

        let transparent_red = UiColor::from_hsla(Hsla {
            h: 0.0,
            s: 1.0,
            l: 0.5,
            a: 0.0,
        });
        assert_eq!(transparent_red.rgba, "#ff000000");

        let grey = UiColor::from_hsla(Hsla {
            h: 0.0,
            s: 0.0,
            l: 0.5,
            a: 1.0,
        });
        assert_eq!(grey.rgba, "#808080ff");
        assert!(grey.rgba == grey.rgba.to_lowercase());
    }

    fn test_node(ref_index: usize, label: Option<&str>, bounds: Option<UiRect>) -> UiSemanticNode {
        UiSemanticNode {
            node_ref: UiNodeRef::new(ref_index),
            accesskit_id: format!("accesskit-{}", ref_index),
            parent: None,
            children: Vec::new(),
            role: "button".to_string(),
            label: label.map(|l| l.to_string()),
            description: None,
            value: None,
            placeholder: None,
            tooltip: None,
            bounds,
            is_focused: false,
            is_tab_stop: false,
            selected: None,
            expanded: None,
            toggled: None,
            numeric_value: None,
            supported_actions: Vec::new(),
            view: None,
            element_id: None,
            source_location: None,
            synthetic: false,
        }
    }

    fn test_hitbox(ref_index: usize, bounds: UiRect) -> UiHitboxInfo {
        UiHitboxInfo {
            node_ref: UiNodeRef::new(ref_index),
            hitbox_id: ref_index as u64 + 100,
            bounds,
            content_mask: UiRect {
                x: 0.0,
                y: 0.0,
                width: 1000.0,
                height: 1000.0,
            },
            is_clipped: false,
            is_visible: true,
            behavior: "press".to_string(),
            is_tab_stop: false,
            owner_ref: None,
            is_occluded: false,
        }
    }

    fn test_text_run(ref_index: usize, text: &str, bounds: UiRect) -> UiTextRunInfo {
        UiTextRunInfo {
            node_ref: UiNodeRef::new(ref_index),
            text: text.to_string(),
            bounds,
            content_mask: UiRect {
                x: 0.0,
                y: 0.0,
                width: 1000.0,
                height: 1000.0,
            },
            is_clipped: false,
            font_size: 14.0,
            color: UiColor {
                h: 0.0,
                s: 0.0,
                l: 0.0,
                a: 1.0,
                rgba: "#000000ff".to_string(),
            },
            truncated: false,
            owner_ref: None,
        }
    }

    #[test]
    fn uisnapshot_lookup_and_target_center() {
        let mut snapshot = UiSnapshot {
            mode: UiSnapshotMode::Semantic,
            frame: UiFrameMeta {
                frame_number: 1,
                window_title: None,
                viewport_width: 800.0,
                viewport_height: 600.0,
                scale_factor: 1.0,
                focused_ref: None,
                active_descendant_ref: None,
                tab_stop_count: 0,
                node_count: 0,
                missing_semantic_count: 0,
            },
            semantic_nodes: vec![
                test_node(
                    0,
                    Some("Ok"),
                    Some(UiRect {
                        x: 0.0,
                        y: 0.0,
                        width: 50.0,
                        height: 20.0,
                    }),
                ),
                test_node(1, Some("Cancel"), None),
            ],
            hitboxes: vec![test_hitbox(
                1,
                UiRect {
                    x: 5.0,
                    y: 5.0,
                    width: 40.0,
                    height: 30.0,
                },
            )],
            text_runs: vec![test_text_run(
                1,
                "hello world",
                UiRect {
                    x: 5.0,
                    y: 5.0,
                    width: 40.0,
                    height: 30.0,
                },
            )],
            visuals: None,
        };
        snapshot.frame.focused_ref = Some(UiNodeRef::new(0));
        snapshot.frame.node_count = snapshot.semantic_nodes.len();

        let node = snapshot.find_node(&UiNodeRef::new(0));
        assert!(node.is_some());
        assert_eq!(node.unwrap().role, "button");

        let by_label = snapshot.find_node_by_label("ok");
        assert!(by_label.is_some());
        assert_eq!(by_label.unwrap().node_ref, UiNodeRef::new(0));

        assert!(snapshot.find_node_by_label("missing").is_none());

        let hitbox = snapshot.find_hitbox(&UiNodeRef::new(1));
        assert_eq!(hitbox.map(|h| h.hitbox_id), Some(101));

        let text = snapshot.find_text_by_content("world");
        assert!(text.is_some());
        assert!(snapshot.find_text_by_content("nope").is_none());

        assert_eq!(
            snapshot.target_center(&UiNodeRef::new(0)),
            Some((25.0, 10.0))
        );
        assert_eq!(
            snapshot.target_center(&UiNodeRef::new(1)),
            Some((25.0, 20.0))
        );
        assert_eq!(snapshot.target_center(&UiNodeRef::new(99)), None);
    }

    #[test]
    fn uisnapshot_target_center_uses_visible_intersection() {
        let mut partial = test_hitbox(
            1,
            UiRect {
                x: 0.0,
                y: 0.0,
                width: 50.0,
                height: 20.0,
            },
        );
        partial.content_mask = UiRect {
            x: 0.0,
            y: 0.0,
            width: 20.0,
            height: 20.0,
        };
        let mut clipped = test_hitbox(
            2,
            UiRect {
                x: 100.0,
                y: 100.0,
                width: 10.0,
                height: 10.0,
            },
        );
        clipped.content_mask = UiRect {
            x: 0.0,
            y: 0.0,
            width: 20.0,
            height: 20.0,
        };
        let snapshot = UiSnapshot {
            mode: UiSnapshotMode::Semantic,
            frame: UiFrameMeta {
                frame_number: 1,
                window_title: None,
                viewport_width: 800.0,
                viewport_height: 600.0,
                scale_factor: 1.0,
                focused_ref: None,
                active_descendant_ref: None,
                tab_stop_count: 0,
                node_count: 0,
                missing_semantic_count: 0,
            },
            semantic_nodes: Vec::new(),
            hitboxes: vec![partial, clipped],
            text_runs: Vec::new(),
            visuals: None,
        };
        assert_eq!(
            snapshot.target_center(&UiNodeRef::new(1)),
            Some((10.0, 10.0))
        );
        assert_eq!(snapshot.target_center(&UiNodeRef::new(2)), None);
    }

    #[test]
    fn uisnapshot_json_round_trip() {
        let snapshot = UiSnapshot {
            mode: UiSnapshotMode::Full,
            frame: UiFrameMeta {
                frame_number: 3,
                window_title: Some("Example window".to_string()),
                viewport_width: 800.0,
                viewport_height: 600.0,
                scale_factor: 2.0,
                focused_ref: Some(UiNodeRef::new(1)),
                active_descendant_ref: None,
                tab_stop_count: 2,
                node_count: 1,
                missing_semantic_count: 0,
            },
            semantic_nodes: vec![test_node(1, Some("title"), None)],
            hitboxes: Vec::new(),
            text_runs: Vec::new(),
            visuals: None,
        };

        let compact = snapshot.to_json_compact();
        let reparsed: UiSnapshot = serde_json::from_str(&compact).expect("compact json parses");
        assert_eq!(reparsed, snapshot);

        let pretty = snapshot.to_json();
        assert!(pretty.starts_with("{\n"));
        let reparsed_pretty: UiSnapshot =
            serde_json::from_str(&pretty).expect("pretty json parses");
        assert_eq!(reparsed_pretty, snapshot);
    }

    #[test]
    fn uisnapshot_diff_reports_changes() {
        let mut previous = UiSnapshot {
            mode: UiSnapshotMode::Semantic,
            frame: UiFrameMeta {
                frame_number: 1,
                window_title: None,
                viewport_width: 800.0,
                viewport_height: 600.0,
                scale_factor: 1.0,
                focused_ref: Some(UiNodeRef::new(0)),
                active_descendant_ref: None,
                tab_stop_count: 1,
                node_count: 2,
                missing_semantic_count: 0,
            },
            semantic_nodes: vec![
                test_node(
                    0,
                    Some("Ok"),
                    Some(UiRect {
                        x: 0.0,
                        y: 0.0,
                        width: 50.0,
                        height: 20.0,
                    }),
                ),
                test_node(3, Some("Gone"), None),
            ],
            hitboxes: Vec::new(),
            text_runs: vec![
                test_text_run(
                    0,
                    "alpha",
                    UiRect {
                        x: 0.0,
                        y: 0.0,
                        width: 20.0,
                        height: 10.0,
                    },
                ),
                test_text_run(
                    3,
                    "gamma",
                    UiRect {
                        x: 0.0,
                        y: 0.0,
                        width: 20.0,
                        height: 10.0,
                    },
                ),
            ],
            visuals: None,
        };
        previous.semantic_nodes[0].value = Some("1".to_string());

        let current = UiSnapshot {
            mode: UiSnapshotMode::Semantic,
            frame: UiFrameMeta {
                frame_number: 2,
                window_title: None,
                viewport_width: 800.0,
                viewport_height: 600.0,
                scale_factor: 1.0,
                focused_ref: Some(UiNodeRef::new(2)),
                active_descendant_ref: None,
                tab_stop_count: 2,
                node_count: 2,
                missing_semantic_count: 0,
            },
            semantic_nodes: vec![
                UiSemanticNode {
                    node_ref: UiNodeRef::new(0),
                    accesskit_id: "accesskit-0".to_string(),
                    parent: None,
                    children: Vec::new(),
                    role: "button".to_string(),
                    label: Some("Okay".to_string()),
                    description: None,
                    value: None,
                    placeholder: None,
                    tooltip: None,
                    bounds: Some(UiRect {
                        x: 0.0,
                        y: 0.0,
                        width: 60.0,
                        height: 20.0,
                    }),
                    is_focused: false,
                    is_tab_stop: false,
                    selected: None,
                    expanded: None,
                    toggled: None,
                    numeric_value: None,
                    supported_actions: Vec::new(),
                    view: None,
                    element_id: None,
                    source_location: None,
                    synthetic: false,
                },
                test_node(2, Some("New"), None),
            ],
            hitboxes: Vec::new(),
            text_runs: vec![
                test_text_run(
                    0,
                    "alpha",
                    UiRect {
                        x: 0.0,
                        y: 0.0,
                        width: 20.0,
                        height: 10.0,
                    },
                ),
                test_text_run(
                    2,
                    "beta",
                    UiRect {
                        x: 0.0,
                        y: 0.0,
                        width: 20.0,
                        height: 10.0,
                    },
                ),
            ],
            visuals: None,
        };

        let diff = current.diff(&previous);
        assert_eq!(diff.frame_from, 1);
        assert_eq!(diff.frame_to, 2);
        assert_eq!(
            diff.focus_changed,
            Some((
                Some("accesskit-0".to_string()),
                Some("accesskit-2".to_string()),
            ))
        );
        assert!(!diff.is_empty());

        assert_eq!(diff.added_nodes.len(), 1);
        assert_eq!(diff.added_nodes[0].key, "accesskit-2");
        assert_eq!(diff.added_nodes[0].label, Some("New".to_string()));

        assert_eq!(diff.removed_nodes.len(), 1);
        assert_eq!(diff.removed_nodes[0].key, "accesskit-3");

        assert_eq!(diff.changed_nodes.len(), 1);
        let change = &diff.changed_nodes[0];
        assert_eq!(change.key, "accesskit-0");
        assert_eq!(change.old_label, Some("Ok".to_string()));
        assert_eq!(change.new_label, Some("Okay".to_string()));
        assert_eq!(change.old_value, Some("1".to_string()));
        assert_eq!(change.new_value, None);
        assert_eq!(
            change.old_bounds,
            Some(UiRect {
                x: 0.0,
                y: 0.0,
                width: 50.0,
                height: 20.0,
            })
        );
        assert_eq!(
            change.new_bounds,
            Some(UiRect {
                x: 0.0,
                y: 0.0,
                width: 60.0,
                height: 20.0,
            })
        );

        assert_eq!(diff.added_text, vec!["beta".to_string()]);
        assert_eq!(diff.removed_text, vec!["gamma".to_string()]);

        assert!(current.diff(&current).is_empty());

        let mut state_changed = previous.clone();
        state_changed.semantic_nodes[0].selected = Some(true);
        state_changed.semantic_nodes[0].expanded = Some(true);
        state_changed.semantic_nodes[0].toggled = Some("on".to_string());
        let state_diff = state_changed.diff(&previous);
        assert_eq!(state_diff.changed_nodes.len(), 1);
        assert_eq!(state_diff.changed_nodes[0].key, "accesskit-0");
    }

    #[test]
    fn uisnapshot_visual_summary_respects_quad_cap() {
        use crate::{
            BorderStyle, ContentMask, Corners, Edges, HitboxId, NativeViewId, PaintNativeView,
            Quad, Shadow, Underline,
        };

        let mut scene = Scene::default();
        scene.quads.push(Quad {
            order: 0,
            border_style: BorderStyle::default(),
            bounds: Bounds {
                origin: Point {
                    x: ScaledPixels(1.0),
                    y: ScaledPixels(2.0),
                },
                size: Size {
                    width: ScaledPixels(3.0),
                    height: ScaledPixels(4.0),
                },
            },
            content_mask: ContentMask {
                bounds: Bounds {
                    origin: Point {
                        x: ScaledPixels(0.0),
                        y: ScaledPixels(0.0),
                    },
                    size: Size {
                        width: ScaledPixels(100.0),
                        height: ScaledPixels(100.0),
                    },
                },
            },
            background: crate::solid_background(Hsla {
                h: 0.0,
                s: 1.0,
                l: 0.5,
                a: 1.0,
            }),
            border_color: Hsla {
                h: 0.0,
                s: 0.0,
                l: 0.0,
                a: 1.0,
            },
            corner_radii: Corners {
                top_left: ScaledPixels(5.5),
                top_right: ScaledPixels(0.0),
                bottom_right: ScaledPixels(0.0),
                bottom_left: ScaledPixels(0.0),
            },
            border_widths: Edges {
                top: ScaledPixels(2.0),
                right: ScaledPixels(0.0),
                bottom: ScaledPixels(0.0),
                left: ScaledPixels(0.0),
            },
        });
        scene.shadows.push(Shadow {
            order: 0,
            blur_radius: ScaledPixels(4.0),
            bounds: Bounds {
                origin: Point {
                    x: ScaledPixels(1.0),
                    y: ScaledPixels(2.0),
                },
                size: Size {
                    width: ScaledPixels(3.0),
                    height: ScaledPixels(4.0),
                },
            },
            corner_radii: Corners {
                top_left: ScaledPixels(1.0),
                top_right: ScaledPixels(0.0),
                bottom_right: ScaledPixels(0.0),
                bottom_left: ScaledPixels(0.0),
            },
            content_mask: ContentMask {
                bounds: Bounds::default(),
            },
            color: Hsla {
                h: 0.0,
                s: 1.0,
                l: 0.5,
                a: 1.0,
            },
            shape_bounds: Bounds::default(),
            shape_corner_radii: Corners::all(ScaledPixels(0.0)),
            inset: false.into(),
            cutout: Default::default(),
            cutout_bounds: Default::default(),
            cutout_corner_radii: Default::default(),
        });
        scene.underlines.push(Underline {
            order: 0,
            wave_thickness: ScaledPixels(1.0),
            bounds: Bounds {
                origin: Point {
                    x: ScaledPixels(5.0),
                    y: ScaledPixels(6.0),
                },
                size: Size {
                    width: ScaledPixels(7.0),
                    height: ScaledPixels(8.0),
                },
            },
            content_mask: ContentMask {
                bounds: Bounds::default(),
            },
            color: Hsla {
                h: 0.0,
                s: 0.0,
                l: 0.0,
                a: 1.0,
            },
            thickness: ScaledPixels(2.0),
            wavy: false.into(),
        });
        scene.native_views.push(PaintNativeView {
            order: 0,
            id: NativeViewId::for_test(42),
            hitbox_id: HitboxId::placeholder(),
            bounds: Bounds {
                origin: Point {
                    x: ScaledPixels(9.0),
                    y: ScaledPixels(10.0),
                },
                size: Size {
                    width: ScaledPixels(11.0),
                    height: ScaledPixels(12.0),
                },
            },
            content_mask: ContentMask {
                bounds: Bounds::default(),
            },
            background: Hsla::default(),
        });

        let summary = visual_summary_from_scene(&scene, 1.0);
        assert_eq!(summary.quad_count, 1);
        assert_eq!(summary.quads.len(), 1);
        let quad = &summary.quads[0];
        assert_eq!(
            quad.bounds,
            UiRect {
                x: 1.0,
                y: 2.0,
                width: 3.0,
                height: 4.0,
            }
        );
        assert_eq!(quad.background_kind, "solid");
        assert_eq!(quad.background.as_ref().unwrap().rgba, "#ff0000ff");
        assert_eq!(quad.border_color.as_ref().unwrap().rgba, "#000000ff");
        assert_eq!(quad.border_width, 2.0);
        assert_eq!(quad.corner_radius, 5.5);

        assert_eq!(summary.shadow_count, 1);
        assert_eq!(summary.shadows.len(), 1);
        let shadow = &summary.shadows[0];
        assert_eq!(
            shadow.bounds,
            UiRect {
                x: 1.0,
                y: 2.0,
                width: 3.0,
                height: 4.0,
            }
        );
        assert_eq!(shadow.color.rgba, "#ff0000ff");
        assert_eq!(shadow.blur_radius, 4.0);
        assert_eq!(shadow.corner_radius, 1.0);
        assert!(!shadow.inset);

        assert_eq!(summary.underline_count, 1);
        assert_eq!(summary.underlines.len(), 1);
        let underline = &summary.underlines[0];
        assert_eq!(
            underline.bounds,
            UiRect {
                x: 5.0,
                y: 6.0,
                width: 7.0,
                height: 8.0,
            }
        );
        assert_eq!(underline.color.rgba, "#000000ff");
        assert_eq!(underline.thickness, 2.0);
        assert!(!underline.wavy);

        assert_eq!(summary.native_view_count, 1);
        assert_eq!(summary.native_views.len(), 1);
        let native_view = &summary.native_views[0];
        assert_eq!(native_view.id, "42");
        assert_eq!(
            native_view.bounds,
            UiRect {
                x: 9.0,
                y: 10.0,
                width: 11.0,
                height: 12.0,
            }
        );

        assert!(summary.images.is_empty());

        // A non-solid background yields None.
        let mut pattern_scene = Scene::default();
        pattern_scene.quads.push(Quad {
            order: 0,
            border_style: BorderStyle::default(),
            bounds: Default::default(),
            content_mask: ContentMask {
                bounds: Default::default(),
            },
            background: crate::pattern_slash(
                Hsla {
                    h: 0.0,
                    s: 0.0,
                    l: 0.0,
                    a: 1.0,
                },
                1.0,
                2.0,
            ),
            border_color: Default::default(),
            corner_radii: Default::default(),
            border_widths: Default::default(),
        });
        let pattern_summary = visual_summary_from_scene(&pattern_scene, 1.0);
        assert_eq!(pattern_summary.quad_count, 1);
        assert_eq!(pattern_summary.quads[0].background_kind, "pattern_slash");
        assert!(pattern_summary.quads[0].background.is_none());

        // HiDPI: all primitives are reported in logical pixels.
        let scaled = visual_summary_from_scene(&scene, 2.0);
        assert_eq!(
            scaled.quads[0].bounds,
            UiRect {
                x: 0.5,
                y: 1.0,
                width: 1.5,
                height: 2.0,
            }
        );
        assert_eq!(scaled.quads[0].border_width, 1.0);
        assert_eq!(scaled.quads[0].corner_radius, 2.75);
        assert_eq!(scaled.shadows[0].blur_radius, 2.0);
        assert_eq!(
            scaled.shadows[0].bounds,
            UiRect {
                x: 0.5,
                y: 1.0,
                width: 1.5,
                height: 2.0,
            }
        );
        assert_eq!(scaled.underlines[0].thickness, 1.0);
        assert_eq!(
            scaled.underlines[0].bounds,
            UiRect {
                x: 2.5,
                y: 3.0,
                width: 3.5,
                height: 4.0,
            }
        );
        assert_eq!(
            scaled.native_views[0].bounds,
            UiRect {
                x: 4.5,
                y: 5.0,
                width: 5.5,
                height: 6.0,
            }
        );

        // A non-finite or non-positive scale factor leaves values unchanged.
        let unscaled = visual_summary_from_scene(&scene, 0.0);
        assert_eq!(unscaled.quads[0].bounds, summary.quads[0].bounds);
        assert_eq!(
            unscaled.shadows[0].blur_radius,
            summary.shadows[0].blur_radius
        );
        assert_eq!(
            unscaled.underlines[0].thickness,
            summary.underlines[0].thickness
        );
    }

    #[test]
    fn uisnapshot_diff_uses_stable_accesskit_id_and_deduplicates_text() {
        let mut previous_node = test_node(1, Some("Save"), None);
        previous_node.accesskit_id = "100".to_string();
        previous_node.node_ref = UiNodeRef::new(1);

        let previous = UiSnapshot {
            mode: UiSnapshotMode::Semantic,
            frame: UiFrameMeta {
                frame_number: 1,
                window_title: None,
                viewport_width: 800.0,
                viewport_height: 600.0,
                scale_factor: 1.0,
                focused_ref: Some(UiNodeRef::new(1)),
                active_descendant_ref: None,
                tab_stop_count: 1,
                node_count: 1,
                missing_semantic_count: 0,
            },
            semantic_nodes: vec![previous_node],
            hitboxes: Vec::new(),
            text_runs: Vec::new(),
            visuals: None,
        };

        let mut inserted_node = test_node(0, Some("Header"), None);
        inserted_node.accesskit_id = "50".to_string();
        inserted_node.node_ref = UiNodeRef::new(1);

        let mut shifted_save = test_node(1, Some("Save"), None);
        shifted_save.accesskit_id = "100".to_string();
        shifted_save.node_ref = UiNodeRef::new(2);

        let current = UiSnapshot {
            mode: UiSnapshotMode::Semantic,
            frame: UiFrameMeta {
                frame_number: 2,
                window_title: None,
                viewport_width: 800.0,
                viewport_height: 600.0,
                scale_factor: 1.0,
                focused_ref: Some(UiNodeRef::new(2)),
                active_descendant_ref: None,
                tab_stop_count: 1,
                node_count: 2,
                missing_semantic_count: 0,
            },
            semantic_nodes: vec![inserted_node, shifted_save],
            hitboxes: Vec::new(),
            text_runs: vec![
                test_text_run(
                    1,
                    "OK",
                    UiRect {
                        x: 0.0,
                        y: 0.0,
                        width: 10.0,
                        height: 10.0,
                    },
                ),
                test_text_run(
                    2,
                    "OK",
                    UiRect {
                        x: 20.0,
                        y: 0.0,
                        width: 10.0,
                        height: 10.0,
                    },
                ),
            ],
            visuals: None,
        };

        let diff = current.diff(&previous);
        assert_eq!(diff.added_nodes.len(), 1);
        assert_eq!(diff.added_nodes[0].key, "50");
        assert!(diff.removed_nodes.is_empty());
        assert!(diff.changed_nodes.is_empty());
        assert_eq!(diff.focus_changed, None);
        assert_eq!(diff.added_text, vec!["OK".to_string()]);
    }
}
