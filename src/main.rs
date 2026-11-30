mod app;
mod clipimg;
mod store;

use std::io::{Read as _, Write as _};
use std::path::PathBuf;
use std::time::Duration;

use app::{AppModel, ClipboardView, apply_palette, load_theme};
use gpui_kit::component::Theme;
use gpui_kit::*;

actions!([
    SelectNext,
    SelectPrev,
    Confirm,
    CopyItem,
    DeleteItem,
    TogglePin,
    ClosePanel,
    FocusSearch,
    FilterNext,
    FilterPrev,
    ClearHistory,
    ToggleTheme
]);

const PANEL_W: f32 = 520.0;
const PANEL_H: f32 = 700.0;

fn bind_keys(cx: &mut App) {
    const INPUT: Option<&str> = Some("Input");
    // Text keys (backspace, delete, p, /, …) belong to the search box while it
    // is focused; the panel shortcuts only apply outside of it.
    const PANEL: Option<&str> = Some("!Input");
    cx.bind_keys([
        KeyBinding::new("up", SelectPrev, PANEL),
        KeyBinding::new("down", SelectNext, PANEL),
        KeyBinding::new("enter", Confirm, PANEL),
        KeyBinding::new("escape", ClosePanel, PANEL),
        KeyBinding::new("p", TogglePin, PANEL),
        KeyBinding::new("delete", DeleteItem, PANEL),
        KeyBinding::new("backspace", DeleteItem, PANEL),
        KeyBinding::new("ctrl-c", CopyItem, PANEL),
        KeyBinding::new("left", FilterPrev, PANEL),
        KeyBinding::new("right", FilterNext, PANEL),
        KeyBinding::new("/", FocusSearch, PANEL),
        // While the search box is focused, arrows / Enter / Esc still drive the
        // panel; typing everything else goes to the input as usual.
        KeyBinding::new("up", SelectPrev, INPUT),
        KeyBinding::new("down", SelectNext, INPUT),
        KeyBinding::new("enter", Confirm, INPUT),
        KeyBinding::new("escape", ClosePanel, INPUT),
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn panel_shortcuts_skip_the_search_box() {
        let predicate = KeyBindingContextPredicate::parse("!Input").unwrap();
        let panel = KeyContext::parse("Panel").unwrap();
        let input = KeyContext::parse("Input").unwrap();
        assert_eq!(predicate.depth_of(&[panel.clone(), input]), None);
        assert!(predicate.depth_of(&[panel]).is_some());
    }
}

/* --------------------------- window geometry --------------------------- */

/// Geometry of the focused window, via xdotool. `None` when unavailable
/// (Wayland, or xdotool not installed).
fn active_window_geometry() -> Option<(f32, f32, f32, f32)> {
    let out = std::process::Command::new("xdotool")
        .args(["getactivewindow", "getwindowgeometry", "--shell"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let field = |key: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(key)?.parse::<f32>().ok())
    };
    let (x, y, w, h) = (
        field("X=")?,
        field("Y=")?,
        field("WIDTH=")?,
        field("HEIGHT=")?,
    );
    (w > 0.0 && h > 0.0).then_some((x, y, w, h))
}

fn panel_bounds(cx: &App) -> Bounds<Pixels> {
    let target = active_window_geometry();
    let displays = cx.displays();

    let display = displays
        .iter()
        .find(|d| {
            let b = d.bounds();
            let Some((x, y, w, h)) = target else {
                return false;
            };
            let (cx0, cy0) = (x + w / 2.0, y + h / 2.0);
            cx0 >= f32::from(b.origin.x)
                && cx0 <= f32::from(b.origin.x) + f32::from(b.size.width)
                && cy0 >= f32::from(b.origin.y)
                && cy0 <= f32::from(b.origin.y) + f32::from(b.size.height)
        })
        .or_else(|| displays.first());

    let Some(display) = display else {
        return Bounds::new(point(px(0.), px(0.)), size(px(PANEL_W), px(PANEL_H)));
    };
    let area = display.bounds();
    let (ax, ay) = (f32::from(area.origin.x), f32::from(area.origin.y));
    let (aw, ah) = (f32::from(area.size.width), f32::from(area.size.height));

    // Prefer the bottom-center of the focused window (where the caret usually
    // is); fall back to the screen center.
    let (mut x, mut y) = match target {
        Some((tx, ty, tw, th)) => (tx + tw / 2.0 - PANEL_W / 2.0, ty + th - PANEL_H - 12.0),
        None => (ax + aw / 2.0 - PANEL_W / 2.0, ay + ah / 2.0 - PANEL_H / 2.0),
    };
    x = x.clamp(ax, ax + aw - PANEL_W);
    y = y.clamp(ay, ay + ah - PANEL_H);

    Bounds::new(point(px(x), px(y)), size(px(PANEL_W), px(PANEL_H)))
}

/* ------------------------------ windows ------------------------------ */

fn close_windows(cx: &mut App) {
    for handle in cx.windows() {
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    }
}

/// Close the panel if open, otherwise open it at the current focus.
fn toggle_panel(cx: &mut App, model: &Entity<AppModel>) {
    let had_window = !cx.windows().is_empty();
    close_windows(cx);
    if !had_window {
        open_panel(cx, model);
    }
}

fn open_panel(cx: &mut App, model: &Entity<AppModel>) {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(panel_bounds(cx))),
        titlebar: None,
        focus: true,
        show: true,
        kind: WindowKind::Normal,
        is_movable: true,
        is_resizable: false,
        is_minimizable: false,
        window_decorations: Some(WindowDecorations::Client),
        window_background: WindowBackgroundAppearance::Transparent,
        app_id: Some("paste-manager-gpui".into()),
        ..Default::default()
    };
    let model = model.clone();
    let _ = open_window(options, cx, move |window, cx| {
        let view = cx.new(|cx| ClipboardView::new(model, window, cx));
        let handle = view.read(cx).focus_handle();
        window.focus(&handle, cx);
        view
    });
    // gpui has no always-on-top / skip-taskbar API; ask the WM over X11.
    let pid = std::process::id().to_string();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(80));
        let _ = std::process::Command::new("xdotool")
            .args([
                "search",
                "--pid",
                &pid,
                "windowstate",
                "--add",
                "above",
                "--add",
                "skip_taskbar",
            ])
            .output();
    });
}

/* --------------------------- summon triggers --------------------------- */

fn socket_path() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    dir.join("paste-manager-gpui.sock")
}

/// `paste-manager-gpui --toggle` from a desktop shortcut / keybinding, or a
/// plain launch asking the running instance to show its panel.
fn send_command(cmd: &str) -> bool {
    let Ok(mut stream) = std::os::unix::net::UnixStream::connect(socket_path()) else {
        return false;
    };
    stream.write_all(cmd.as_bytes()).is_ok()
}

/// Unix socket listener; every connection tells the running instance what to do.
fn spawn_ipc_listener() -> (
    std::sync::mpsc::Sender<String>,
    std::sync::mpsc::Receiver<String>,
) {
    let (tx, rx) = std::sync::mpsc::channel();
    let path = socket_path();
    let sender = tx.clone();
    std::thread::spawn(move || {
        let bind = |path: &std::path::Path| std::os::unix::net::UnixListener::bind(path);
        let listener = match bind(&path) {
            Ok(l) => l,
            Err(_) => {
                // Stale socket from a crashed run.
                let _ = std::fs::remove_file(&path);
                match bind(&path) {
                    Ok(l) => l,
                    Err(e) => {
                        eprintln!("[paste] IPC socket 绑定失败: {e}");
                        return;
                    }
                }
            }
        };
        for mut stream in listener.incoming().flatten() {
            let mut buf = [0u8; 16];
            let n = stream.read(&mut buf).unwrap_or(0);
            let cmd = String::from_utf8_lossy(&buf[..n]).to_string();
            let cmd = if cmd.is_empty() { "toggle".to_string() } else { cmd };
            if sender.send(cmd).is_err() {
                break;
            }
        }
    });
    (tx, rx)
}

/* -------------------------------- tray -------------------------------- */

/// StatusNotifierItem in the system tray; menu items are sent as commands down
/// the same channel the hotkey/IPC loop already polls.
fn spawn_tray(tx: std::sync::mpsc::Sender<String>) {
    use ksni::blocking::TrayMethods as _;
    use ksni::menu::StandardItem;
    use std::sync::LazyLock;

    struct PasteTray {
        tx: std::sync::mpsc::Sender<String>,
    }

    fn command(label: &str, cmd: &str) -> ksni::MenuItem<PasteTray> {
        let (label, cmd) = (label.to_string(), cmd.to_string());
        StandardItem {
            label,
            activate: Box::new(move |tray: &mut PasteTray| {
                let _ = tray.tx.send(cmd.clone());
            }),
            ..Default::default()
        }
        .into()
    }

    impl ksni::Tray for PasteTray {
        fn id(&self) -> String {
            "paste-manager-gpui".into()
        }

        fn title(&self) -> String {
            "粘贴板管理器".into()
        }

        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            static ICON: LazyLock<ksni::Icon> = LazyLock::new(|| {
                let img = image::load_from_memory_with_format(
                    include_bytes!("../appimage/paste-manager-gpui.png"),
                    image::ImageFormat::Png,
                )
                .expect("打包图标")
                .to_rgba8();
                // Tray draws at ~16-32px; a 256px pixmap is wasted D-Bus traffic.
                let img = image::imageops::resize(
                    &img,
                    64,
                    64,
                    image::imageops::FilterType::Lanczos3,
                );
                let mut data = img.into_raw();
                for pixel in data.chunks_exact_mut(4) {
                    pixel.rotate_right(1); // rgba -> argb32 (network byte order)
                }
                ksni::Icon {
                    width: 64,
                    height: 64,
                    data,
                }
            });
            vec![ICON.clone()]
        }

        fn activate(&mut self, _x: i32, _y: i32) {
            let _ = self.tx.send("toggle".into());
        }

        fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
            vec![
                command("打开面板", "toggle"),
                command("清空历史", "clear"),
                ksni::MenuItem::Separator,
                command("退出", "quit"),
            ]
        }
    }

    match (PasteTray { tx }).spawn() {
        // Keep the handle alive; dropping it shuts the tray down.
        Ok(handle) => std::mem::forget(handle),
        Err(e) => eprintln!("[paste] 系统托盘不可用: {e}"),
    }
}

fn spawn_hotkey_listener(
    cx: &mut App,
    model: Entity<AppModel>,
    ipc: std::sync::mpsc::Receiver<String>,
) {
    use global_hotkey::{
        GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
        hotkey::{Code, HotKey, Modifiers},
    };

    match GlobalHotKeyManager::new() {
        Ok(manager) => {
            match manager.register(HotKey::new(
                Some(Modifiers::SHIFT | Modifiers::CONTROL),
                Code::KeyX,
            )) {
                Ok(()) => {
                    // Keep the manager (and its X11 connection) alive.
                    std::mem::forget(manager);
                }
                Err(e) => eprintln!("[paste] Shift+Ctrl+X 注册失败（Wayland 下请用 --toggle 快捷键）: {e}"),
            }
        }
        Err(e) => eprintln!("[paste] 全局快捷键不可用: {e}"),
    }

    cx.spawn(async move |cx: &mut AsyncApp| loop {
        cx.background_executor()
            .timer(Duration::from_millis(80))
            .await;
        let mut hotkey = false;
        while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
            if event.state == HotKeyState::Pressed {
                hotkey = true;
            }
        }
        let command = ipc.try_iter().next();
        if hotkey {
            cx.update(|cx| toggle_panel(cx, &model));
        } else if let Some(command) = command {
            cx.update(|cx| match command.as_str() {
                "show" => {
                    if cx.windows().is_empty() {
                        open_panel(cx, &model);
                    }
                }
                "clear" => model.update(cx, |m, cx| {
                    let _ = m.store.clear_unpinned();
                    m.reload(cx);
                }),
                "quit" => cx.quit(),
                _ => toggle_panel(cx, &model),
            });
        }
    })
    .detach();
}

fn main() {
    // Single instance: hand the request to the running process and exit.
    let toggle = std::env::args().any(|a| a == "--toggle");
    if send_command(if toggle { "toggle" } else { "show" }) {
        return;
    }

    application()
        .with_quit_mode(QuitMode::Explicit)
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx: &mut App| {
            gpui_kit::init(cx);
            Theme::change(load_theme(), None, cx);
            apply_palette(cx);
            bind_keys(cx);

            let model = cx.new(AppModel::new);
            let (tx, ipc) = spawn_ipc_listener();
            spawn_tray(tx);
            spawn_hotkey_listener(cx, model.clone(), ipc);
            open_panel(cx, &model);
        });
}
