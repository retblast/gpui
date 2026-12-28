//! Opt-in Unix domain socket IPC bridge for live UI snapshot inspection and
//! interaction.
//!
//! All socket I/O runs on background threads. Every command is forwarded over
//! an async channel to a foreground task on GPUI's executor so `App` and
//! `Window` are never accessed off the foreground thread.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[cfg(unix)]
use crate::{
    Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput,
    UiNodeRef, UiSnapshotOptions, point, px,
};
use crate::{AnyWindowHandle, App, UiSnapshotMode};

pub(crate) const MAX_IPC_LINE_BYTES: usize = 64 * 1024;

/// Line-delimited JSON request accepted by the UI snapshot socket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum UiSnapshotIpcRequest {
    /// Health check that replies with `{"pong": true}`.
    Ping,
    /// Enables or disables UI snapshot capture for the window.
    Enable {
        /// Desired capture state.
        enabled: bool,
    },
    /// Captures and returns a [`crate::UiSnapshot`] for the window.
    Snapshot {
        /// Snapshot detail level.
        #[serde(default)]
        mode: UiSnapshotMode,
        /// Include clipped or hidden items when true.
        #[serde(default)]
        include_hidden: bool,
    },
    /// Dispatches a real left click at the center of `node_ref`.
    ClickRef {
        /// Ephemeral node reference (for example `"e3"`).
        #[serde(rename = "ref")]
        node_ref: String,
    },
    /// Dispatches a real mouse move to the center of `node_ref`.
    HoverRef {
        /// Ephemeral node reference (for example `"e3"`).
        #[serde(rename = "ref")]
        node_ref: String,
    },
    /// Dispatches an AccessKit action to the node with `accesskit_id`.
    A11yAction {
        /// Raw AccessKit node id string.
        accesskit_id: String,
        /// Action name (`Click`, `Focus`, `Increment`, `Decrement`, `Expand`, `Collapse`).
        action: String,
    },
}

/// Line-delimited JSON response returned by the UI snapshot socket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiSnapshotIpcResponse {
    /// Whether the command succeeded.
    pub ok: bool,
    /// Command payload when `ok` is `true`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
    /// Error message when `ok` is `false`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl UiSnapshotIpcResponse {
    /// Builds a successful response with an optional JSON result.
    pub fn ok(result: Option<serde_json::Value>) -> Self {
        Self {
            ok: true,
            result,
            error: None,
        }
    }

    /// Builds an error response with a human-readable message.
    pub fn err(msg: impl Into<String>) -> Self {
        Self {
            ok: false,
            result: None,
            error: Some(msg.into()),
        }
    }
}

/// Guard object for a running UI snapshot Unix socket server.
///
/// Dropping this handle signals the background accept loop to stop and removes
/// the socket file.
pub struct UiSnapshotIpcHandle {
    path: PathBuf,
    running: Arc<AtomicBool>,
    _thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for UiSnapshotIpcHandle {
    fn drop(&mut self) {
        self.running.store(false, Ordering::SeqCst);
        if let Some(thread) = self._thread.take() {
            let _ = thread.join();
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(unix)]
fn parse_accesskit_action(raw: &str) -> Option<accesskit::Action> {
    match raw {
        "Click" | "click" => Some(accesskit::Action::Click),
        "Focus" | "focus" => Some(accesskit::Action::Focus),
        "Increment" | "increment" => Some(accesskit::Action::Increment),
        "Decrement" | "decrement" => Some(accesskit::Action::Decrement),
        "Expand" | "expand" => Some(accesskit::Action::Expand),
        "Collapse" | "collapse" => Some(accesskit::Action::Collapse),
        _ => None,
    }
}

#[cfg(unix)]
#[derive(Debug, PartialEq, Eq)]
enum ReadLineStatus {
    Eof,
    Line,
    Pending,
    TooLong,
}

#[cfg(unix)]
fn read_line_bounded<R: std::io::BufRead>(
    reader: &mut R,
    buf: &mut String,
    max_bytes: usize,
) -> std::io::Result<ReadLineStatus> {
    use std::io::{BufRead, Read};

    let remaining = max_bytes.saturating_sub(buf.len());
    let mut limited = reader.by_ref().take(remaining as u64 + 1);
    let read = limited.read_line(buf)?;
    if read == 0 {
        return if buf.is_empty() {
            Ok(ReadLineStatus::Eof)
        } else {
            Ok(ReadLineStatus::Line)
        };
    }
    if buf.len() > max_bytes {
        return Ok(ReadLineStatus::TooLong);
    }
    if buf.ends_with('\n') {
        Ok(ReadLineStatus::Line)
    } else {
        Ok(ReadLineStatus::Pending)
    }
}

#[cfg(unix)]
fn prepare_socket_path(path: &std::path::Path) -> std::io::Result<()> {
    use std::os::unix::fs::FileTypeExt;
    match std::fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_socket() {
                std::fs::remove_file(path)?;
            } else {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    "path exists and is not a unix socket",
                ));
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    Ok(())
}

#[cfg(unix)]
pub(crate) fn start_ui_snapshot_socket(
    path: PathBuf,
    handle: AnyWindowHandle,
    cx: &mut App,
) -> std::io::Result<UiSnapshotIpcHandle> {
    use std::io::{BufReader, Write};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;

    prepare_socket_path(&path)?;
    let listener = UnixListener::bind(&path)?;
    listener.set_nonblocking(true)?;
    let mut perms = std::fs::metadata(&path)?.permissions();
    perms.set_mode(0o600);
    std::fs::set_permissions(&path, perms)?;

    let running = Arc::new(AtomicBool::new(true));
    let (tx, rx) = async_channel::unbounded::<(
        UiSnapshotIpcRequest,
        async_channel::Sender<UiSnapshotIpcResponse>,
    )>();

    let run = running.clone();
    let thread = std::thread::spawn(move || {
        while run.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let tx = tx.clone();
                    let run_client = run.clone();
                    std::thread::spawn(move || {
                        let Ok(cloned) = stream.try_clone() else {
                            return;
                        };
                        let mut reader = BufReader::new(cloned);
                        let mut stream = stream;
                        stream
                            .set_read_timeout(Some(std::time::Duration::from_millis(200)))
                            .ok();
                        let mut line = String::new();
                        loop {
                            if !run_client.load(Ordering::SeqCst) {
                                break;
                            }
                            match read_line_bounded(&mut reader, &mut line, MAX_IPC_LINE_BYTES) {
                                Ok(ReadLineStatus::Eof) => break,
                                Ok(ReadLineStatus::Pending) => continue,
                                Ok(ReadLineStatus::TooLong) => {
                                    let resp = UiSnapshotIpcResponse::err(
                                        "request line exceeds maximum length",
                                    );
                                    if let Ok(json) = serde_json::to_string(&resp) {
                                        let _ = writeln!(stream, "{json}");
                                        let _ = stream.flush();
                                    }
                                    break;
                                }
                                Ok(ReadLineStatus::Line) => {
                                    if line.trim().is_empty() {
                                        line.clear();
                                        continue;
                                    }
                                    let req: UiSnapshotIpcRequest =
                                        match serde_json::from_str(&line) {
                                            Ok(r) => r,
                                            Err(e) => {
                                                let resp = UiSnapshotIpcResponse::err(format!(
                                                    "parse error: {e}"
                                                ));
                                                if let Ok(json) = serde_json::to_string(&resp) {
                                                    let _ = writeln!(stream, "{json}");
                                                    let _ = stream.flush();
                                                }
                                                line.clear();
                                                continue;
                                            }
                                        };
                                    let (rtx, rrx) = async_channel::unbounded();
                                    if tx.send_blocking((req, rtx)).is_err() {
                                        break;
                                    }
                                    if let Ok(resp) = rrx.recv_blocking()
                                        && let Ok(json) = serde_json::to_string(&resp)
                                    {
                                        let _ = writeln!(stream, "{json}");
                                        let _ = stream.flush();
                                    }
                                    line.clear();
                                }
                                Err(ref e)
                                    if e.kind() == std::io::ErrorKind::WouldBlock
                                        || e.kind() == std::io::ErrorKind::TimedOut =>
                                {
                                    if !run_client.load(Ordering::SeqCst) {
                                        break;
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                    });
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(_) => break,
            }
        }
    });

    cx.spawn(async move |cx| {
        while let Ok((req, rtx)) = rx.recv().await {
            let resp = handle
                .update(cx, |_, window, cx| match req {
                    UiSnapshotIpcRequest::Ping => {
                        UiSnapshotIpcResponse::ok(Some(serde_json::json!({ "pong": true })))
                    }
                    UiSnapshotIpcRequest::Enable { enabled } => {
                        window.set_ui_snapshot_enabled(enabled);
                        UiSnapshotIpcResponse::ok(Some(serde_json::json!({ "enabled": enabled })))
                    }
                    UiSnapshotIpcRequest::Snapshot {
                        mode,
                        include_hidden,
                    } => {
                        window.draw(cx).clear(cx);
                        let snap = window.ui_snapshot(UiSnapshotOptions {
                            mode,
                            include_hidden,
                        });
                        match serde_json::to_value(&snap) {
                            Ok(value) => UiSnapshotIpcResponse::ok(Some(value)),
                            Err(err) => {
                                UiSnapshotIpcResponse::err(format!("serialize error: {err}"))
                            }
                        }
                    }
                    UiSnapshotIpcRequest::ClickRef { node_ref } => {
                        window.draw(cx).clear(cx);
                        let snap = window.ui_snapshot(UiSnapshotOptions {
                            mode: UiSnapshotMode::Layout,
                            include_hidden: false,
                        });
                        let target = UiNodeRef(node_ref.clone());
                        let Some((x, y)) = snap.target_center(&target) else {
                            return UiSnapshotIpcResponse::err(format!(
                                "no bounds for ref {node_ref}"
                            ));
                        };
                        let position = point(px(x), px(y));
                        window.dispatch_event(
                            PlatformInput::MouseDown(MouseDownEvent {
                                button: MouseButton::Left,
                                position,
                                modifiers: Modifiers::none(),
                                click_count: 1,
                                first_mouse: false,
                            }),
                            cx,
                        );
                        window.dispatch_event(
                            PlatformInput::MouseUp(MouseUpEvent {
                                button: MouseButton::Left,
                                position,
                                modifiers: Modifiers::none(),
                                click_count: 1,
                            }),
                            cx,
                        );
                        UiSnapshotIpcResponse::ok(Some(serde_json::json!({ "x": x, "y": y })))
                    }
                    UiSnapshotIpcRequest::HoverRef { node_ref } => {
                        window.draw(cx).clear(cx);
                        let snap = window.ui_snapshot(UiSnapshotOptions {
                            mode: UiSnapshotMode::Layout,
                            include_hidden: false,
                        });
                        let target = UiNodeRef(node_ref.clone());
                        let Some((x, y)) = snap.target_center(&target) else {
                            return UiSnapshotIpcResponse::err(format!(
                                "no bounds for ref {node_ref}"
                            ));
                        };
                        let position = point(px(x), px(y));
                        window.dispatch_event(
                            PlatformInput::MouseMove(MouseMoveEvent {
                                position,
                                pressed_button: None,
                                modifiers: Modifiers::none(),
                            }),
                            cx,
                        );
                        UiSnapshotIpcResponse::ok(Some(serde_json::json!({ "x": x, "y": y })))
                    }
                    UiSnapshotIpcRequest::A11yAction {
                        accesskit_id,
                        action,
                    } => {
                        let Some(target_node) = super::a11y::A11y::parse_node_id(&accesskit_id)
                        else {
                            return UiSnapshotIpcResponse::err(format!(
                                "invalid accesskit_id: {accesskit_id}"
                            ));
                        };
                        let Some(action) = parse_accesskit_action(&action) else {
                            return UiSnapshotIpcResponse::err(format!(
                                "unsupported action: {action}"
                            ));
                        };
                        let handled = window.handle_a11y_action(
                            accesskit::ActionRequest {
                                action,
                                target_tree: accesskit::TreeId::ROOT,
                                target_node,
                                data: None,
                            },
                            cx,
                        );
                        UiSnapshotIpcResponse::ok(Some(serde_json::json!({ "handled": handled })))
                    }
                })
                .unwrap_or_else(|_| UiSnapshotIpcResponse::err("window unavailable"));
            let _ = rtx.send(resp).await;
        }
    })
    .detach();

    Ok(UiSnapshotIpcHandle {
        path,
        running,
        _thread: Some(thread),
    })
}

#[cfg(not(unix))]
pub(crate) fn start_ui_snapshot_socket(
    _path: PathBuf,
    _handle: AnyWindowHandle,
    _cx: &mut App,
) -> std::io::Result<UiSnapshotIpcHandle> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "UI snapshot Unix socket IPC is only supported on Unix platforms",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipc_request_response_json_round_trip() {
        let requests = [
            UiSnapshotIpcRequest::Ping,
            UiSnapshotIpcRequest::Enable { enabled: true },
            UiSnapshotIpcRequest::Snapshot {
                mode: UiSnapshotMode::Full,
                include_hidden: true,
            },
            UiSnapshotIpcRequest::ClickRef {
                node_ref: "e3".to_string(),
            },
            UiSnapshotIpcRequest::HoverRef {
                node_ref: "e4".to_string(),
            },
            UiSnapshotIpcRequest::A11yAction {
                accesskit_id: "42".to_string(),
                action: "Click".to_string(),
            },
        ];

        for req in requests {
            let json = serde_json::to_string(&req).expect("serialize request");
            let decoded: UiSnapshotIpcRequest =
                serde_json::from_str(&json).expect("deserialize request");
            assert_eq!(decoded, req);
        }

        let ok = UiSnapshotIpcResponse::ok(Some(serde_json::json!({ "pong": true })));
        let ok_json = serde_json::to_string(&ok).expect("serialize ok response");
        assert!(!ok_json.contains("error"));
        assert_eq!(
            serde_json::from_str::<UiSnapshotIpcResponse>(&ok_json).unwrap(),
            ok
        );

        let err = UiSnapshotIpcResponse::err("boom");
        let err_json = serde_json::to_string(&err).expect("serialize err response");
        assert!(!err_json.contains("result"));
        assert_eq!(
            serde_json::from_str::<UiSnapshotIpcResponse>(&err_json).unwrap(),
            err
        );
    }

    #[cfg(unix)]
    #[test]
    fn prepare_socket_path_refuses_regular_file() {
        let dir = std::env::temp_dir().join(format!(
            "gpui-ui-snapshot-ipc-test-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("socket");
        std::fs::write(&path, b"keep").unwrap();
        let err = prepare_socket_path(&path).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&path).unwrap(), b"keep");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn ipc_parse_accesskit_action_supported() {
        assert_eq!(
            parse_accesskit_action("Click"),
            Some(accesskit::Action::Click)
        );
        assert_eq!(
            parse_accesskit_action("increment"),
            Some(accesskit::Action::Increment)
        );
        assert_eq!(
            parse_accesskit_action("Collapse"),
            Some(accesskit::Action::Collapse)
        );
        assert_eq!(parse_accesskit_action("Unknown"), None);
        assert_eq!(parse_accesskit_action(""), None);
    }

    #[cfg(unix)]
    #[test]
    fn ipc_read_line_bounded_enforces_limit() {
        let mut reader = std::io::Cursor::new(b"{\"cmd\":\"ping\"}\n");
        let mut buf = String::new();
        assert_eq!(
            read_line_bounded(&mut reader, &mut buf, 64).unwrap(),
            ReadLineStatus::Line
        );
        assert_eq!(buf, "{\"cmd\":\"ping\"}\n");
        buf.clear();
        assert_eq!(
            read_line_bounded(&mut reader, &mut buf, 64).unwrap(),
            ReadLineStatus::Eof
        );

        // Partial chunks accumulate until newline.
        let mut part1 = std::io::Cursor::new(b"{\"cmd\":");
        assert_eq!(
            read_line_bounded(&mut part1, &mut buf, 64).unwrap(),
            ReadLineStatus::Pending
        );
        let mut part2 = std::io::Cursor::new(b"\"ping\"}\n");
        assert_eq!(
            read_line_bounded(&mut part2, &mut buf, 64).unwrap(),
            ReadLineStatus::Line
        );
        assert_eq!(buf, "{\"cmd\":\"ping\"}\n");
        buf.clear();

        let oversized = vec![b'x'; MAX_IPC_LINE_BYTES + 128];
        let mut big_reader = std::io::Cursor::new(oversized);
        assert_eq!(
            read_line_bounded(&mut big_reader, &mut buf, MAX_IPC_LINE_BYTES).unwrap(),
            ReadLineStatus::TooLong
        );
    }
}
