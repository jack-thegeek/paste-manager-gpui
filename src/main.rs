mod app;
mod clipimg;
mod store;

use std::io::{Read as _, Write as _};
use std::path::PathBuf;
use std::time::Duration;

use app::{AppModel, ClipboardView, apply_palette, db_path, load_theme};
use gpui_kit::component::Theme;
use gpui_kit::*;
use store::{Kind, Store};

actions!([
    SelectNext,
    SelectPrev,
    Confirm,
    CopyItem,
    DeleteItem,
    TogglePin,
    ClosePanel,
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

/// Usable screen area (top bar and dock excluded) from `_NET_WORKAREA`, as
/// `(x, y, width)`. `None` when xprop is unavailable.
fn work_area() -> Option<(f32, f32, f32)> {
    let out = std::process::Command::new("xprop")
        .args(["-root", "-notype", "_NET_WORKAREA"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut fields = text
        .split('=')
        .nth(1)?
        .split(',')
        .map(|f| f.trim().parse::<f32>().ok());
    Some((fields.next()??, fields.next()??, fields.next()??))
}

/// Monitors as `(x, y, width, height)`, from `xrandr --listmonitors`.
fn monitors() -> Vec<(f32, f32, f32, f32)> {
    let Ok(out) = std::process::Command::new("xrandr")
        .arg("--listmonitors")
        .output()
    else {
        return Vec::new();
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| {
            // ` 0: +*HDMI-1 1920/600x1080/330+0+0  HDMI-1`
            let (size, offset) = line.split_whitespace().nth(2)?.split_once('+')?;
            let (width, height) = size.split_once('x')?;
            let (x, y) = offset.split_once('+')?;
            Some((
                x.parse().ok()?,
                y.parse().ok()?,
                width.split('/').next()?.parse().ok()?,
                height.split('/').next()?.parse().ok()?,
            ))
        })
        .collect()
}

/// Screen coordinates of the pointer, via xdotool. `None` when unavailable.
fn pointer() -> Option<(f32, f32)> {
    let out = std::process::Command::new("xdotool")
        .args(["getmouselocation", "--shell"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let field = |key: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(key)?.parse::<f32>().ok())
    };
    Some((field("X=")?, field("Y=")?))
}

/// The panel is a tray popup, so it hangs off the top-right corner of the
/// monitor the tray icon sits on — the one under the pointer when it was
/// clicked — just below the top bar. Returns `(left, right, y)`.
fn panel_anchor() -> (f32, f32, f32) {
    let found = monitors();
    let under_pointer = pointer().and_then(|(x, y)| {
        found
            .iter()
            .copied()
            .find(|(mx, my, mw, mh)| x >= *mx && x <= mx + mw && y >= *my && y <= my + mh)
    });
    let (mx, my, mw, _) = under_pointer
        .or_else(|| found.first().copied())
        .unwrap_or((0.0, 0.0, PANEL_W, PANEL_H));

    // 顶栏高度取 `_NET_WORKAREA` 的 y 偏移，免得面板压住顶栏图标。
    let top_bar = work_area().map(|(_, y, _)| y).unwrap_or(0.0);
    (mx, mx + mw, my + top_bar + 8.0)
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
    let (left, right, top) = panel_anchor();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(px(right - PANEL_W - 16.0), px(top)),
            size(px(PANEL_W), px(PANEL_H)),
        ))),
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
    // Mutter 不听客户端建窗时给的坐标（窗口会被居中），所以开窗后自己挪过去。
    std::thread::spawn(move || {
        // `xdotool search` 会把它后面的参数当成搜索模式，所以先取窗口 id，
        // 再逐条下发命令。
        let pid = std::process::id().to_string();
        let mut ids = String::new();
        for _ in 0..10 {
            std::thread::sleep(Duration::from_millis(60));
            ids = String::from_utf8_lossy(
                &std::process::Command::new("xdotool")
                    .args(["search", "--pid", &pid])
                    .output()
                    .map(|o| o.stdout)
                    .unwrap_or_default(),
            )
            .into_owned();
            if !ids.trim().is_empty() {
                break;
            }
        }
        for id in ids.split_whitespace() {
            // 实际窗口可能比 PANEL_W 宽（gpui 启动态 560x740），按实测宽度贴边。
            let width = std::process::Command::new("xdotool")
                .args(["getwindowgeometry", "--shell", id])
                .output()
                .ok()
                .and_then(|o| {
                    String::from_utf8_lossy(&o.stdout)
                        .lines()
                        .find_map(|l| l.strip_prefix("WIDTH=")?.parse::<f32>().ok())
                })
                .unwrap_or(PANEL_W);
            let x = (right - width - 16.0).max(left).round().to_string();
            let y = top.round().to_string();
            let _ = std::process::Command::new("xdotool")
                .args(["windowmove", id, &x, &y])
                .output();
        }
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
fn spawn_tray(tx: std::sync::mpsc::Sender<String>, store: Store) {
    use ksni::blocking::TrayMethods as _;
    use ksni::menu::StandardItem;
    use std::sync::LazyLock;

    struct PasteTray {
        tx: std::sync::mpsc::Sender<String>,
        /// 只读连接，用来给菜单取最近几条历史。
        store: Store,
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

    /// 菜单一行放得下的摘要：压成单行、最多 40 字；图片补上时间以便区分。
    fn label(item: &store::Item) -> String {
        let mut text = item.preview.split_whitespace().collect::<Vec<_>>().join(" ");
        if item.kind == Kind::Image {
            if let Some(ts) = chrono::DateTime::from_timestamp_millis(item.ts) {
                text = format!(
                    "{text} {}",
                    ts.with_timezone(&chrono::Local).format("%m-%d %H:%M")
                );
            }
        }
        if text.chars().count() > 40 {
            text = text.chars().take(40).collect::<String>() + "…";
        }
        text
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

        // GNOME 的 appindicator 扩展把左键单击固定给菜单（双击才发 Activate），
        // 中键才直达 SecondaryActivate；这是顶栏一次点击打开面板的唯一通路。
        fn secondary_activate(&mut self, _x: i32, _y: i32) {
            let _ = self.tx.send("toggle".into());
        }

        fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
            let mut menu: Vec<ksni::MenuItem<Self>> = self
                .store
                .recent(5)
                .unwrap_or_default()
                .iter()
                .map(|item| command(&label(item), &format!("copy:{}", item.id)))
                .collect();
            if !menu.is_empty() {
                menu.push(ksni::MenuItem::Separator);
            }
            menu.extend([
                command("打开面板", "toggle"),
                command("清空历史", "clear"),
                ksni::MenuItem::Separator,
                command("退出", "quit"),
            ]);
            menu
        }
    }

    match (PasteTray { tx, store }).spawn() {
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
                // 托盘菜单里的历史条目。
                other if other.starts_with("copy:") => {
                    if let Ok(id) = other[5..].parse::<i64>() {
                        model.update(cx, |m, _| m.copy_by_id(id));
                    }
                }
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

    // 面板窗口走 XWayland：Wayland 下 toplevel 的位置由合成器决定（gpui 会把窗口
    // origin 清零），只有 X11 窗口才能让 Mutter 按我们给的坐标摆到右上角。
    // 剪贴板本来就走的 X11（arboard 没开 wayland-data-control），两者一致。
    let mut environment = GraphicalEnvironment::detect();
    if environment.x11_display.as_ref().is_some_and(|d| !d.is_empty()) {
        environment.wayland_display = None;
    }

    application()
        .with_windowing(WindowingRequest::Windowed(environment))
        .with_quit_mode(QuitMode::Explicit)
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx: &mut App| {
            gpui_kit::init(cx);
            Theme::change(load_theme(), None, cx);
            apply_palette(cx);
            bind_keys(cx);

            let model = cx.new(AppModel::new);
            let (tx, ipc) = spawn_ipc_listener();
            // 托盘自己开一条只读连接取最近几条；打不开就不放历史条目。
            match Store::open(&db_path()) {
                Ok(store) => spawn_tray(tx, store),
                Err(e) => eprintln!("[paste] 托盘读不到数据库 {e:?}，菜单不含历史"),
            }
            spawn_hotkey_listener(cx, model.clone(), ipc);
            open_panel(cx, &model);
        });
}
