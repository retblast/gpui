use gpui::{
    Context, InteractiveElement, IntoElement, ParentElement, Render, StatefulInteractiveElement,
    Styled, TestAppContext, UiSnapshotMode, UiSnapshotOptions, Window, div, px, rgb,
};

struct CounterView {
    count: usize,
    blocked: bool,
}

impl Render for CounterView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .bg(rgb(0x111111))
            .child(div().child(format!("Count: {}", self.count)))
            .child(
                div()
                    .id("increment-button")
                    .role(gpui::Role::Button)
                    .aria_label("Increment")
                    .w(px(160.0))
                    .h(px(40.0))
                    .bg(rgb(0x2244aa))
                    .child("Increment")
                    .on_click(cx.listener(|this, _event, _window, cx| {
                        this.count += 1;
                        cx.notify();
                    })),
            );

        if self.blocked {
            root = root.child(
                div()
                    .id("overlay")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .block_mouse_except_scroll(),
            );
        }

        root
    }
}

#[gpui::test]
fn ui_snapshot_toggle_capture_click_and_diff(cx: &mut TestAppContext) {
    let (_view, mut cx) = cx.add_window_view(|_window, _cx| CounterView {
        count: 0,
        blocked: false,
    });

    // Disabled by default: no semantic nodes or text runs recorded.
    let disabled = cx.ui_snapshot(UiSnapshotOptions {
        mode: UiSnapshotMode::Full,
        include_hidden: false,
    });
    assert!(disabled.semantic_nodes.is_empty());
    assert!(disabled.text_runs.is_empty());

    // Enable snapshots and capture a full snapshot.
    cx.set_ui_snapshot_enabled(true);
    let before = cx.ui_snapshot(UiSnapshotOptions {
        mode: UiSnapshotMode::Full,
        include_hidden: false,
    });
    assert!(before.text_runs.iter().any(|run| run.text == "Count: 0"));
    assert!(before.text_runs.iter().any(|run| run.text == "Increment"));
    assert!(!before.hitboxes.is_empty());
    assert!(before.visuals.as_ref().is_some_and(|v| v.quad_count > 0));

    let button = before
        .find_node_by_label("Increment")
        .expect("expected Increment button in semantic tree");
    assert_eq!(button.role, "Button");
    let button_ref = button.node_ref.clone();

    // Click through the real hit-testing/event path.
    assert!(cx.ui_click_ref(&before, &button_ref));
    let after = cx.ui_snapshot(UiSnapshotOptions {
        mode: UiSnapshotMode::Full,
        include_hidden: false,
    });
    assert!(after.text_runs.iter().any(|run| run.text == "Count: 1"));

    let diff = after.diff(&before);
    assert!(!diff.is_empty());
    assert!(diff.added_text.iter().any(|t| t == "Count: 1"));
    assert!(diff.removed_text.iter().any(|t| t == "Count: 0"));
}

#[gpui::test]
fn ui_click_ref_respects_blocking_overlay(cx: &mut TestAppContext) {
    let (view, mut cx) = cx.add_window_view(|_window, _cx| CounterView {
        count: 0,
        blocked: true,
    });

    cx.set_ui_snapshot_enabled(true);
    let snapshot = cx.ui_snapshot(UiSnapshotOptions {
        mode: UiSnapshotMode::Layout,
        include_hidden: false,
    });
    let button_ref = snapshot
        .find_node_by_label("Increment")
        .expect("expected Increment button in semantic tree")
        .node_ref
        .clone();

    assert!(cx.ui_click_ref(&snapshot, &button_ref));
    cx.read(|app| {
        assert_eq!(view.read(app).count, 0);
    });
}

struct SnapshotFeaturesView {
    blocked: bool,
    clipped_overlay: bool,
    unlabeled_text: bool,
}

impl Render for SnapshotFeaturesView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .bg(rgb(0x111111))
            .child(
                div()
                    .id("increment-button")
                    .role(gpui::Role::Button)
                    .aria_label("Increment")
                    .w(px(160.0))
                    .h(px(40.0))
                    .bg(rgb(0x2244aa))
                    .child("Increment")
                    .on_click(cx.listener(|_this, _event, _window, _cx| {})),
            );

        if self.unlabeled_text {
            root = root.child(div().child("Unlabeled note"));
        }

        if self.clipped_overlay {
            root = root.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(px(0.0))
                    .h(px(0.0))
                    .overflow_hidden()
                    .child(div().w(px(1000.0)).h(px(1000.0)).occlude()),
            );
        }

        if self.blocked {
            root = root.child(
                div()
                    .id("overlay")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .block_mouse_except_scroll(),
            );
        }

        root
    }
}

#[gpui::test]
fn ui_snapshot_owner_links_hitbox_and_text_to_semantic_node(cx: &mut TestAppContext) {
    let (_view, mut cx) = cx.add_window_view(|_window, _cx| SnapshotFeaturesView {
        blocked: false,
        clipped_overlay: false,
        unlabeled_text: false,
    });
    cx.set_ui_snapshot_enabled(true);
    let snapshot = cx.ui_snapshot(UiSnapshotOptions {
        mode: UiSnapshotMode::Full,
        include_hidden: false,
    });

    let button = snapshot
        .find_node_by_label("Increment")
        .expect("expected Increment button in semantic tree")
        .clone();
    assert_eq!(button.role, "Button");
    let button_ref = button.node_ref;

    let hitbox = snapshot
        .hitboxes
        .iter()
        .find(|hitbox| hitbox.owner_ref.as_ref() == Some(&button_ref))
        .expect("expected a hitbox owned by the Increment button");
    assert_eq!(hitbox.owner_ref.as_ref(), Some(&button_ref));

    let text = snapshot
        .text_runs
        .iter()
        .find(|run| run.text == "Increment")
        .expect("expected Increment text run");
    assert_eq!(text.owner_ref.as_ref(), Some(&button_ref));
}

#[gpui::test]
fn ui_snapshot_missing_semantic_count_for_unlabeled_text(cx: &mut TestAppContext) {
    let (_view, mut cx) = cx.add_window_view(|_window, _cx| SnapshotFeaturesView {
        blocked: false,
        clipped_overlay: false,
        unlabeled_text: true,
    });
    cx.set_ui_snapshot_enabled(true);
    let snapshot = cx.ui_snapshot(UiSnapshotOptions {
        mode: UiSnapshotMode::Full,
        include_hidden: false,
    });

    assert!(
        snapshot.frame.missing_semantic_count > 0,
        "expected an un-ID'd text div to be counted as missing a semantic owner"
    );
    let unlabeled = snapshot
        .text_runs
        .iter()
        .find(|run| run.text == "Unlabeled note")
        .expect("expected unlabeled text run");
    assert_eq!(unlabeled.owner_ref, None);
}

#[gpui::test]
fn ui_snapshot_button_occluded_by_blocking_overlay(cx: &mut TestAppContext) {
    let (_view, mut cx) = cx.add_window_view(|_window, _cx| SnapshotFeaturesView {
        blocked: true,
        clipped_overlay: false,
        unlabeled_text: false,
    });
    cx.set_ui_snapshot_enabled(true);
    let snapshot = cx.ui_snapshot(UiSnapshotOptions {
        mode: UiSnapshotMode::Full,
        include_hidden: false,
    });
    let button_ref = snapshot
        .find_node_by_label("Increment")
        .expect("expected Increment button in semantic tree")
        .node_ref
        .clone();
    let hitbox = snapshot
        .hitboxes
        .iter()
        .find(|hitbox| hitbox.owner_ref.as_ref() == Some(&button_ref))
        .expect("expected a hitbox owned by the Increment button");
    assert!(
        hitbox.is_occluded,
        "blocking overlay should occlude the button"
    );
}

#[gpui::test]
fn ui_snapshot_button_not_occluded_without_overlay(cx: &mut TestAppContext) {
    let (_view, mut cx) = cx.add_window_view(|_window, _cx| SnapshotFeaturesView {
        blocked: false,
        clipped_overlay: false,
        unlabeled_text: false,
    });
    cx.set_ui_snapshot_enabled(true);
    let snapshot = cx.ui_snapshot(UiSnapshotOptions {
        mode: UiSnapshotMode::Full,
        include_hidden: false,
    });
    let button_ref = snapshot
        .find_node_by_label("Increment")
        .expect("expected Increment button in semantic tree")
        .node_ref
        .clone();
    let hitbox = snapshot
        .hitboxes
        .iter()
        .find(|hitbox| hitbox.owner_ref.as_ref() == Some(&button_ref))
        .expect("expected a hitbox owned by the Increment button");
    assert!(!hitbox.is_occluded, "no overlay should occlude the button");
}

#[gpui::test]
fn ui_snapshot_clipped_blocking_overlay_does_not_occlude(cx: &mut TestAppContext) {
    let (_view, mut cx) = cx.add_window_view(|_window, _cx| SnapshotFeaturesView {
        blocked: false,
        clipped_overlay: true,
        unlabeled_text: false,
    });
    cx.set_ui_snapshot_enabled(true);
    // Include hidden hitboxes so the clipped-away blocker is visible in the
    // snapshot and would have falsely occluded the button before the fix.
    let snapshot = cx.ui_snapshot(UiSnapshotOptions {
        mode: UiSnapshotMode::Full,
        include_hidden: true,
    });
    let button_ref = snapshot
        .find_node_by_label("Increment")
        .expect("expected Increment button in semantic tree")
        .node_ref
        .clone();
    let button = snapshot
        .hitboxes
        .iter()
        .find(|hitbox| hitbox.owner_ref.as_ref() == Some(&button_ref))
        .expect("expected a hitbox owned by the Increment button");
    assert!(
        !button.is_occluded,
        "a clipped-away blocking hitbox must not occlude the button"
    );

    let (x, y) = button.bounds.center();
    let clipped_blocker = snapshot
        .hitboxes
        .iter()
        .find(|hitbox| {
            hitbox.hitbox_id != button.hitbox_id
                && hitbox.behavior == "BlockMouse"
                && hitbox.bounds.contains(x, y)
                && !hitbox.content_mask.contains(x, y)
        })
        .expect("expected a clipped-away blocking hitbox covering the button center");
    assert!(clipped_blocker.is_clipped);
}
