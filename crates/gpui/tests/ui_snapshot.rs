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
