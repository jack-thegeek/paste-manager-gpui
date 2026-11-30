//! App state (clipboard watcher + history) and the panel view.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, Theme, ThemeMode,
    input::{Input, InputEvent, InputState},
    scroll::{Scrollbar, ScrollbarMode},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Div, Entity, FocusHandle, Focusable as _, FontWeight, Hsla,
    Image, ImageFormat, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Stateful, StatefulInteractiveElement as _, Styled as _, Subscription,
    UniformListScrollHandle, WeakEntity, Window, div, img, px, rgb, transparent_black,
    uniform_list,
};

use crate::store::{Item, Kind, Store};
use crate::{
    ClearHistory, ClosePanel, Confirm, CopyItem, DeleteItem, FilterNext, FilterPrev, FocusSearch,
    SelectNext, SelectPrev, TogglePin, ToggleTheme,
};

const POLL_MS: u64 = 400;

fn now_ms() -> i64 {
    chrono::Local::now().timestamp_millis()
}

fn hex_sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(bytes);
    format!("{:x}", h.finalize())
}

/// `$XDG_DATA_HOME/paste-manager/paste.db`, overridable with `PASTE_MANAGER_DB`.
pub fn db_path() -> PathBuf {
    if let Some(p) = std::env::var_os("PASTE_MANAGER_DB") {
        return PathBuf::from(p);
    }
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share")
        });
    base.join("paste-manager").join("paste.db")
}

fn theme_path() -> PathBuf {
    db_path().with_file_name("theme")
}

pub fn load_theme() -> ThemeMode {
    match std::fs::read_to_string(theme_path()).ok().as_deref() {
        Some("dark") => ThemeMode::Dark,
        _ => ThemeMode::Light,
    }
}

pub fn toggle_theme(cx: &mut App) {
    let next = if cx.theme().mode.is_dark() {
        ThemeMode::Light
    } else {
        ThemeMode::Dark
    };
    Theme::change(next, None, cx);
    apply_palette(cx);
    let _ = std::fs::write(theme_path(), if next.is_dark() { "dark" } else { "light" });
}

fn tint(hex: u32) -> Hsla {
    rgb(hex).into()
}

/// Repaints the built-in theme in the app's light green palette. Run it after
/// every [`Theme::change`], which loads the registered colors over these.
pub fn apply_palette(cx: &mut App) {
    let dark = Theme::global(cx).mode.is_dark();
    Theme::update(cx, |theme| {
        // Round the window frame itself, or the square root surface behind the
        // panel shows through at the corners.
        theme.window_radius = px(20.);
        let c = &mut theme.colors;
        let (bg, fg, border, muted, muted_fg) = if dark {
            (0x101C16, 0xDCEEE2, 0x2A4436, 0x182A21, 0x9BB8A5)
        } else {
            (0xF2FAF4, 0x17281D, 0xCFE7D6, 0xE4F3E8, 0x5F7C69)
        };
        let (primary, primary_hover, primary_active, primary_fg) = if dark {
            (0x63C68E, 0x74D49D, 0x52B07B, 0x08130C)
        } else {
            (0x45A46F, 0x52B47D, 0x3B9062, 0xFFFFFF)
        };
        let (input, selection, list_hover, list_active) = if dark {
            (0x35543F, 0x2E6B49, 0x1E3327, 0x26452F)
        } else {
            (0xBFDCC8, 0xB6E3C4, 0xE7F6EB, 0xD6F0DE)
        };
        let (scrollbar, thumb, thumb_hover) = if dark {
            (0x16281E, 0x40614D, 0x4E745C)
        } else {
            (0xE4F3E8, 0x9ACFAE, 0x7EBE96)
        };

        c.background = tint(bg);
        c.foreground = tint(fg);
        c.border = tint(border);
        c.window_border = tint(border);
        c.muted = tint(muted);
        c.muted_foreground = tint(muted_fg);

        c.primary = tint(primary);
        c.primary_hover = tint(primary_hover);
        c.primary_active = tint(primary_active);
        c.primary_foreground = tint(primary_fg);
        c.button_primary = tint(primary);
        c.button_primary_hover = tint(primary_hover);
        c.button_primary_active = tint(primary_active);
        c.button_primary_foreground = tint(primary_fg);
        c.ring = tint(primary);
        c.caret = tint(primary);

        c.secondary = tint(muted);
        c.secondary_hover = tint(list_hover);
        c.secondary_active = tint(list_active);
        c.secondary_foreground = tint(muted_fg);
        c.accent = tint(list_active);
        c.accent_foreground = tint(fg);
        c.button = tint(bg);
        c.button_hover = tint(list_hover);
        c.button_active = tint(list_active);
        c.button_foreground = tint(fg);
        c.popover = tint(bg);
        c.popover_foreground = tint(fg);

        c.input = tint(input);
        c.selection = tint(selection);
        c.list = tint(bg);
        c.list_even = tint(bg);
        c.list_head = tint(muted);
        c.list_hover = tint(list_hover);
        c.list_active = tint(list_active);
        c.list_active_border = tint(primary);
        c.list_highlight_foreground = tint(primary);
        c.tab = tint(muted);
        c.tab_active = tint(list_active);
        c.tab_active_foreground = tint(fg);
        c.tab_foreground = tint(muted_fg);
        c.tab_bar = tint(muted);
        c.tab_bar_segmented = tint(muted);
        c.title_bar = tint(bg);
        c.status_bar = tint(bg);
        c.group_box = tint(muted);
        c.group_box_foreground = tint(fg);
        c.skeleton = tint(muted);

        c.success = tint(primary);
        c.success_hover = tint(primary_hover);
        c.success_active = tint(primary_active);
        c.success_foreground = tint(primary_fg);
        c.green = tint(primary);
        c.green_light = tint(thumb);

        c.scrollbar = tint(scrollbar);
        c.scrollbar_thumb = tint(thumb);
        c.scrollbar_thumb_hover = tint(thumb_hover);
    });
}

/* ------------------------------- model ------------------------------- */

pub struct AppModel {
    pub store: Store,
    pub items: Vec<Item>,
    clipboard: Option<arboard::Clipboard>,
    last_text: String,
    last_image_sig: String,
    tick: u32,
}

impl AppModel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let store = match Store::open(&db_path()) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("[paste] 无法打开数据库 {:?}: {e}，改用内存库", db_path());
                Store::open(std::path::Path::new(":memory:")).expect("in-memory sqlite")
            }
        };
        let items = store.list().unwrap_or_default();
        let mut clipboard = arboard::Clipboard::new().ok();
        let last_text = clipboard
            .as_mut()
            .and_then(|c| c.get_text().ok())
            .unwrap_or_default();

        let model = Self {
            store,
            items,
            clipboard,
            last_text,
            last_image_sig: String::new(),
            tick: 0,
        };

        // Watcher lives on the model so history keeps filling while the panel
        // is closed.
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut gpui_kit::AsyncApp| loop {
            cx.background_executor()
                .timer(Duration::from_millis(POLL_MS))
                .await;
            if this.update(cx, |this, cx| this.poll(cx)).is_err() {
                break;
            }
        })
        .detach();

        model
    }

    fn poll(&mut self, cx: &mut Context<Self>) {
        let Some(clip) = &mut self.clipboard else { return };
        self.tick = self.tick.wrapping_add(1);
        let mut changed = false;

        if let Ok(text) = clip.get_text() {
            if !text.is_empty() && text != self.last_text {
                self.last_text = text.clone();
                match self.store.add_text(&text, now_ms()) {
                    Ok(added) => changed |= added,
                    Err(e) => eprintln!("[paste] 写入文本失败: {e}"),
                }
            }
        }

        // Reading + PNG-encoding an image is expensive; sample every 3rd tick.
        if self.tick % 3 == 0
            && let Ok(image) = clip.get_image()
            && let Some(png) = encode_png(image.width, image.height, &image.bytes)
        {
            let hash = hex_sha256(&png);
            if hash != self.last_image_sig {
                self.last_image_sig = hash;
                match self.store.add_png(&png, now_ms()) {
                    Ok(added) => changed |= added,
                    Err(e) => eprintln!("[paste] 写入图片失败: {e}"),
                }
            }
        }

        if changed {
            self.reload(cx);
        }
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.items = self.store.list().unwrap_or_default();
        cx.notify();
    }

    pub fn set_clipboard_text(&mut self, text: &str) {
        if let Some(clip) = &mut self.clipboard {
            let _ = clip.set_text(text);
        }
        self.last_text = text.to_string();
    }

    pub fn set_clipboard_png(&mut self, png: &[u8]) {
        if let Ok(decoded) =
            image::load_from_memory_with_format(png, image::ImageFormat::Png)
        {
            let rgba = decoded.to_rgba8();
            if let Some(clip) = &mut self.clipboard {
                let _ = clip.set_image(arboard::ImageData {
                    width: rgba.width() as usize,
                    height: rgba.height() as usize,
                    bytes: rgba.into_raw().into(),
                });
            }
        }
        self.last_image_sig = hex_sha256(png);
    }
}

fn encode_png(width: usize, height: usize, rgba: &[u8]) -> Option<Vec<u8>> {
    let img = image::RgbaImage::from_raw(width as u32, height as u32, rgba.to_vec())?;
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

/* ------------------------------- view ------------------------------- */

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    All,
    Text,
    Image,
    Pinned,
}

impl Filter {
    fn label(self) -> &'static str {
        match self {
            Filter::All => "全部",
            Filter::Text => "文本",
            Filter::Image => "图片",
            Filter::Pinned => "置顶",
        }
    }

    fn step(self, forward: bool) -> Self {
        const ORDER: [Filter; 4] = [Filter::All, Filter::Text, Filter::Image, Filter::Pinned];
        let i = ORDER.iter().position(|f| *f == self).unwrap_or(0);
        let n = ORDER.len();
        ORDER[if forward { (i + 1) % n } else { (i + n - 1) % n }]
    }
}

pub struct ClipboardView {
    model: Entity<AppModel>,
    search: Entity<InputState>,
    filter: Filter,
    selected: usize,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    _subs: Vec<Subscription>,
}

impl ClipboardView {
    pub fn new(model: Entity<AppModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("搜索…"));
        let on_search = cx.subscribe_in(&search, window, |this, _, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.selected = 0;
                cx.notify();
            }
        });
        let on_model = cx.observe(&model, |this, _, cx| {
            this.clamp(cx);
            cx.notify();
        });

        // Close when the panel loses focus, but only once it has been active —
        // an override-redirect window may never report activation on some WMs.
        cx.spawn_in(window, async move |_this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(500))
                .await;
            let mut was_active = false;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
                let active = cx.update(|window, _| window.is_window_active());
                match active {
                    Ok(true) => was_active = true,
                    Ok(false) if was_active => {
                        let _ = cx.update(|window, _| window.remove_window());
                        break;
                    }
                    Ok(false) => {}
                    Err(_) => break,
                }
            }
        })
        .detach();

        Self {
            model,
            search,
            filter: Filter::All,
            selected: 0,
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            _subs: vec![on_search, on_model],
        }
    }

    /// Focus target for the panel itself (so /, arrows, P etc. reach actions
    /// without stealing focus into the search box).
    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub fn search_handle(&self, cx: &App) -> FocusHandle {
        self.search.read(cx).focus_handle(cx)
    }

    fn query(&self, cx: &App) -> String {
        self.search.read(cx).value().to_lowercase()
    }

    /// Indices into `model.items` passing the current filter + search.
    fn visible(&self, cx: &App) -> Vec<usize> {
        let q = self.query(cx);
        let model = self.model.read(cx);
        model
            .items
            .iter()
            .enumerate()
            .filter(|(_, it)| match self.filter {
                Filter::Pinned => it.pinned,
                Filter::All => !it.pinned,
                Filter::Text => !it.pinned && it.kind == Kind::Text,
                Filter::Image => !it.pinned && it.kind == Kind::Image,
            })
            .filter(|(_, it)| {
                q.is_empty()
                    || (it.kind == Kind::Text && it.data.to_lowercase().contains(&q))
                    || (it.kind == Kind::Image && "图片".contains(&q))
            })
            .map(|(i, _)| i)
            .collect()
    }

    fn clamp(&mut self, cx: &App) {
        let len = self.visible(cx).len();
        if self.selected >= len {
            self.selected = len.saturating_sub(1);
        }
    }

    fn item_at(&self, cx: &App, row: usize) -> Option<Item> {
        let visible = self.visible(cx);
        let idx = *visible.get(row)?;
        self.model.read(cx).items.get(idx).cloned()
    }

    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let len = self.visible(cx).len();
        if len == 0 {
            return;
        }
        let next = self.selected as isize + delta;
        self.selected = next.clamp(0, len as isize - 1) as usize;
        self.scroll.scroll_to_item(self.selected, gpui_kit::ScrollStrategy::Center);
        cx.notify();
    }

    fn copy(&mut self, item: &Item, cx: &mut Context<Self>) {
        match item.kind {
            Kind::Text => {
                let text = item.data.clone();
                self.model.update(cx, |m, _| m.set_clipboard_text(&text));
            }
            Kind::Image => {
                if let Some(png) = self.model.read(cx).store.blob(item.id) {
                    self.model.update(cx, |m, _| m.set_clipboard_png(&png));
                }
            }
        }
    }

    /// Copy the item and close the panel; pasting is left to the user's own
    /// Ctrl+V, which is the only way that works under Wayland.
    fn copy_and_close(&mut self, item: &Item, window: &mut Window, cx: &mut Context<Self>) {
        self.copy(item, cx);
        window.remove_window();
    }

    fn delete(&mut self, id: i64, cx: &mut Context<Self>) {
        self.model.update(cx, |m, cx| {
            let _ = m.store.delete(id);
            m.reload(cx);
        });
    }

    fn toggle_pin(&mut self, id: i64, cx: &mut Context<Self>) {
        self.model.update(cx, |m, cx| {
            let _ = m.store.toggle_pin(id);
            m.reload(cx);
        });
    }

    /* ---------------------------- actions ---------------------------- */

    fn on_select_next(&mut self, _: &SelectNext, _: &mut Window, cx: &mut Context<Self>) {
        self.move_selection(1, cx);
    }

    fn on_select_prev(&mut self, _: &SelectPrev, _: &mut Window, cx: &mut Context<Self>) {
        self.move_selection(-1, cx);
    }

    fn on_confirm(&mut self, _: &Confirm, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(item) = self.item_at(cx, self.selected) {
            self.copy_and_close(&item, window, cx);
        }
    }

    fn on_copy(&mut self, _: &CopyItem, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(item) = self.item_at(cx, self.selected) {
            self.copy(&item, cx);
        }
    }

    fn on_delete(&mut self, _: &DeleteItem, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(item) = self.item_at(cx, self.selected) {
            self.delete(item.id, cx);
        }
    }

    fn on_toggle_pin(&mut self, _: &TogglePin, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(item) = self.item_at(cx, self.selected) {
            self.toggle_pin(item.id, cx);
        }
    }

    fn on_close(&mut self, _: &ClosePanel, window: &mut Window, _: &mut Context<Self>) {
        window.remove_window();
    }

    fn on_focus_search(&mut self, _: &FocusSearch, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.search_handle(cx), cx);
    }

    fn on_filter_next(&mut self, _: &FilterNext, _: &mut Window, cx: &mut Context<Self>) {
        self.filter = self.filter.step(true);
        self.selected = 0;
        cx.notify();
    }

    fn on_filter_prev(&mut self, _: &FilterPrev, _: &mut Window, cx: &mut Context<Self>) {
        self.filter = self.filter.step(false);
        self.selected = 0;
        cx.notify();
    }

    fn on_toggle_theme(&mut self, _: &ToggleTheme, _: &mut Window, cx: &mut Context<Self>) {
        toggle_theme(cx);
    }

    /* ----------------------------- render ---------------------------- */

    fn header(&self, count: usize, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let (primary, primary_fg) = (theme.primary, theme.primary_foreground);
        let (muted, fg, border, accent) = (
            theme.muted_foreground,
            theme.foreground,
            theme.border,
            theme.accent,
        );

        // Text button; the library's Button hardcodes an arrow cursor.
        let action = |id: &'static str, label: &'static str| -> Stateful<Div> {
            div()
                .id(id)
                .cursor_pointer()
                .px_3()
                .py(px(5.))
                .rounded(px(8.))
                .text_sm()
                .text_color(muted)
                .hover(move |d| d.bg(accent).text_color(fg))
                .child(label)
        };

        // Segmented control: a tinted track with a solid pill for the active tab.
        let mut tabs = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .p_1()
            .rounded(px(12.))
            .bg(muted.opacity(0.10));
        for (i, f) in [Filter::All, Filter::Text, Filter::Image, Filter::Pinned]
            .into_iter()
            .enumerate()
        {
            let active = f == self.filter;
            tabs = tabs.child(
                div()
                    .id(("tab", i))
                    .cursor_pointer()
                    .px_3()
                    .py(px(5.))
                    .rounded(px(9.))
                    .text_sm()
                    .when(active, move |d| d.bg(primary).text_color(primary_fg))
                    .when(!active, move |d| {
                        d.text_color(muted).hover(move |d| d.text_color(fg))
                    })
                    .child(f.label())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.filter = f;
                        this.selected = 0;
                        cx.notify();
                    })),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap_3()
            .px_4()
            .pt_4()
            .pb_3()
            .border_b_1()
            .border_color(border)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("粘贴板"),
                    )
                    .child(
                        div()
                            .px_2()
                            .py(px(1.))
                            .rounded_full()
                            .bg(muted.opacity(0.12))
                            .text_xs()
                            .text_color(muted)
                            .child(format!("{count}")),
                    )
                    .child(div().flex_1())
                    .child(
                        action(
                            "theme",
                            if cx.theme().mode.is_dark() {
                                "亮色"
                            } else {
                                "暗色"
                            },
                        )
                        .on_click(cx.listener(|_, _, _, cx| toggle_theme(cx))),
                    )
                    .child(
                        action("clear", "清空").on_click(cx.listener(|this, _, _, cx| {
                            this.model.update(cx, |m, cx| {
                                let _ = m.store.clear_unpinned();
                                m.reload(cx);
                            });
                        })),
                    )
                    .child(
                        action("close", "×")
                            .on_click(cx.listener(|_, _, window, _| window.remove_window())),
                    ),
            )
            .child(Input::new(&self.search).large())
            .child(div().flex().flex_row().items_center().child(tabs))
    }

    fn footer(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let hint = |key: &'static str, what: &'static str| {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .px(px(6.))
                        .py(px(2.))
                        .rounded(px(6.))
                        .bg(muted.opacity(0.14))
                        .text_xs()
                        .text_color(muted)
                        .child(key),
                )
                .child(div().text_xs().text_color(muted).child(what))
        };

        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_x_3()
            .gap_y_1()
            .px_4()
            .py_3()
            .border_t_1()
            .border_color(border)
            .child(hint("↑↓", "选择"))
            .child(hint("Enter", "复制并关闭"))
            .child(hint("/", "搜索"))
            .child(hint("Del", "删除"))
            .child(hint("Esc", "关闭"))
    }
}

fn hhmm(ts: i64) -> String {
    use chrono::TimeZone as _;
    chrono::Local
        .timestamp_millis_opt(ts)
        .single()
        .map(|d| d.format("%H:%M").to_string())
        .unwrap_or_default()
}

fn render_row(
    this: &Entity<ClipboardView>,
    model: &Entity<AppModel>,
    item: &Item,
    row: usize,
    selected: bool,
    cx: &mut App,
) -> impl IntoElement {
    let theme = cx.theme();
    let (active, hover, border, muted, primary, danger) = (
        theme.list_active,
        theme.list_hover,
        theme.border,
        theme.muted_foreground,
        theme.primary,
        theme.danger,
    );
    let pin_color = if item.pinned {
        primary
    } else {
        muted.opacity(0.55)
    };
    let time = hhmm(item.ts);
    let id = item.id;
    let pinned = item.pinned;

    let pin = div()
        .id(("pin", row))
        .cursor_pointer()
        .w(px(24.))
        .h(px(28.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .text_base()
        .text_color(pin_color)
        .child(if pinned { "★" } else { "☆" })
        .hover(move |d| d.text_color(primary))
        .on_click({
            let this = this.clone();
            move |_, _, cx| this.update(cx, |this, cx| this.toggle_pin(id, cx))
        });

    let mut content = div()
        .flex_1()
        .min_w(px(0.))
        .flex()
        .flex_col()
        .justify_center()
        .gap_1();
    if item.kind == Kind::Image {
        let png = model.read(cx).store.blob(id);
        if let Some(png) = png {
            let image = Image::from_bytes(ImageFormat::Png, png);
            content = content.child(
                div()
                    .h(px(44.))
                    .w(px(76.))
                    .overflow_hidden()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(border)
                    .child(img(Arc::new(image)).size_full()),
            );
        } else {
            content = content.child(div().text_base().child("[图片]"));
        }
    } else {
        content = content.child(div().truncate().text_base().child(item.preview.clone()));
    }
    content = content.child(div().text_xs().text_color(muted).child(time));

    let content = content
        .id(("open", row))
        .cursor_pointer()
        .on_click({
            let this = this.clone();
            move |_, window, cx| {
                this.update(cx, |this, cx| {
                    this.selected = row;
                    if let Some(item) = this.item_at(cx, row) {
                        this.copy_and_close(&item, window, cx);
                    }
                })
            }
        });

    let del = div()
        .id(("del", row))
        .cursor_pointer()
        .w(px(28.))
        .h(px(28.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .text_base()
        .text_color(muted)
        .child("×")
        .hover(move |d| d.bg(danger.opacity(0.12)).text_color(danger))
        .on_click({
            let this = this.clone();
            move |_, _, cx| this.update(cx, |this, cx| this.delete(id, cx))
        });

    div()
        .id(("row", row))
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .gap_3()
        .h(px(68.))
        .px_3()
        .rounded(px(12.))
        .when(selected, |d| d.bg(active))
        .when(!selected, move |d| d.hover(move |d| d.bg(hover)))
        .child(
            div()
                .w(px(3.))
                .h(px(26.))
                .rounded_full()
                .when(selected, move |d| d.bg(primary)),
        )
        .child(pin)
        .child(content)
        .child(del)
}

impl Render for ClipboardView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.clamp(cx);
        let visible = self.visible(cx);
        let count = visible.len();
        let has_items = count > 0;
        let selected = self.selected;
        let this = cx.entity();
        let model = self.model.clone();
        let scroll = self.scroll.clone();
        let focus = self.focus.clone();

        let theme = cx.theme();
        let (bg, fg, border, muted) = (
            theme.background,
            theme.foreground,
            theme.border,
            theme.muted_foreground,
        );

        let header = self.header(count, cx);
        let footer = self.footer(cx);

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(bg)
            .text_color(fg)
            .border_1()
            .border_color(border)
            .rounded(px(20.))
            .overflow_hidden()
            .track_focus(&focus)
            .on_action(cx.listener(Self::on_select_next))
            .on_action(cx.listener(Self::on_select_prev))
            .on_action(cx.listener(Self::on_confirm))
            .on_action(cx.listener(Self::on_copy))
            .on_action(cx.listener(Self::on_delete))
            .on_action(cx.listener(Self::on_toggle_pin))
            .on_action(cx.listener(Self::on_close))
            .on_action(cx.listener(Self::on_focus_search))
            .on_action(cx.listener(Self::on_filter_next))
            .on_action(cx.listener(Self::on_filter_prev))
            .on_action(cx.listener(Self::on_toggle_theme))
            .on_action(cx.listener(|this, _: &ClearHistory, _, cx| {
                this.model.update(cx, |m, cx| {
                    let _ = m.store.clear_unpinned();
                    m.reload(cx);
                });
            }))
            .child(header)
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .px_2()
                    .py_2()
                    .overflow_hidden()
                    .when(has_items, |d| {
                        d.child(
                            div()
                                .relative()
                                .size_full()
                                .child(
                                    // Leave a gutter so the scrollbar never covers the
                                    // delete button at the end of a row.
                                    div().size_full().pr(px(16.)).child(
                                        uniform_list(
                                            "history",
                                            visible.len(),
                                            move |range, _window, cx| {
                                                range
                                                    .map(|row| {
                                                        let idx = visible[row];
                                                        let item =
                                                            model.read(cx).items[idx].clone();
                                                        render_row(
                                                            &this, &model, &item, row,
                                                            row == selected, cx,
                                                        )
                                                        .into_any_element()
                                                    })
                                                    .collect()
                                            },
                                        )
                                        .track_scroll(&scroll)
                                        .h_full(),
                                    ),
                                )
                                // Always visible so it can be grabbed, not only found by hover.
                                .child(
                                    div().absolute().inset_0().child(
                                        Scrollbar::vertical(&scroll)
                                            .mode(ScrollbarMode::Always)
                                            .styles(|s| {
                                                s.track(|t| t.bg(transparent_black()))
                                                    .track_hover(|t| t.bg(transparent_black()))
                                                    .track_active(|t| t.bg(transparent_black()))
                                            })
                                            .viewport_from_layout(),
                                    ),
                                ),
                        )
                    })
                    .when(!has_items, |d| {
                        d.items_center()
                            .justify_center()
                            .gap_1()
                            .child(div().text_base().text_color(muted).child("暂无记录"))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(muted.opacity(0.7))
                                    .child("复制文本或图片后会自动出现在这里"),
                            )
                    }),
            )
            .child(footer)
    }
}
