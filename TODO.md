# Paste Manager · GPUI 重构 TODO

> 目标：用 [GPUI Kit](https://gpui-kit.com/zh-CN/)（Rust）重写 Electron 版粘贴板管理器，功能对齐 `../paste-manager`。
> 进度记录规则：每完成一项，把 `[ ]` 改成 `[x]`，并在文末「进度日志」追加一行（日期 + 做了什么 + 验证方式）。

## 0. 环境与骨架

- [x] 新建项目 `~/workplace/paste-manager-gpui`，`cargo init`
- [x] 依赖：`gpui-kit 0.11`、`rusqlite(bundled)`、`arboard`、`sha2`、`image(png)`、`chrono`、`global-hotkey`
- [ ] 安装 Linux 构建依赖（需要 sudo，见 README「运行」）
- [x] `cargo build` 通过，能弹出窗口（本次用 `RUST_FONTCONFIG_DLOPEN=1` + `-L /tmp/opencode/pmlib` 临时绕过缺失的 dev 包；正常构建仍需装依赖）

## 1. 数据层（SQLite，兼容旧库表结构）

- [x] `history` 表：`id/type/data/blob/preview/ts/pinned/pos/sig`（与 Electron 版同构，便于迁移）
- [x] 文本/图片按 `sha256(sig)` 去重，保留原 `pinned/pos`
- [x] 上限 300 条，超限优先淘汰最旧的未置顶项
- [x] 置顶 / 取消置顶、删除、清空未置顶、置顶排序（`reorder_pinned` 已有，UI 未接）
- [x] 单元测试 5 个（dedup / 排序 / trim / clear / reorder），`cargo test` 全绿

## 2. 剪贴板采集

- [x] `arboard` 轮询：文本 400ms，图片每 3 拍（≈1.2s）
- [x] 文本直接入库；图片 RGBA → PNG → `blob` 入库
- [x] 自身写入剪贴板后同步 `last_text/last_image_sig`，避免“复制后又被重新插到最前”
- [x] 采集循环挂在 AppModel 上，无窗口时也持续记录

## 3. 主界面（对齐旧版交互）

- [x] 搜索框（`InputState`，支持中文 IME）
- [x] 分类标签：全部 / 文本 / 图片 / 置顶
- [x] 历史列表（`uniform_list` 虚拟滚动，固定行高 56px）
- [x] 选中高亮、↑↓ 移动、自动滚动到可见
- [x] 单击/Enter = 复制并关闭面板；Ctrl+C = 仅复制（不模拟粘贴）
- [x] `P` 置顶、`Del` 删除、`←→` 切分类、`Esc` 关闭（`/` 聚焦搜索已移除）
- [x] 清空历史按钮、亮/暗主题切换（记忆到 `theme` 文件）
- [x] 图片条目显示缩略图
- [ ] 置顶项拖拽排序（旧版用 SortableJS）
- [ ] 行内按钮改为悬停显示（现在 ★ / × 常显）

## 4. 窗口与系统集成

- [x] 无边框面板（`WindowDecorations::Client` + 透明背景 + 圆角）
- [ ] 置顶 / 不占任务栏：原来那行 `xdotool windowstate` 是错命令（xdotool 无此命令，一直没生效），已删；面板只靠焦点置顶
- [x] 全局快捷键 `Shift+Ctrl+X`（`global-hotkey`，X11 有效），再按一次收起
- [x] **单实例 + IPC**：`paste-manager-gpui --toggle` 通过 `$XDG_RUNTIME_DIR/paste-manager-gpui.sock` 通知已运行实例收起/唤出（Wayland 下由系统自定义快捷键调用）
- [x] 打开时定位到工作区右上角（`_NET_WORKAREA` + `xdotool windowmove`；Mutter 不听客户端建窗时的坐标）
- [x] 粘贴：写剪贴板 → 关窗，由用户自己按 Ctrl+V（原 150ms `xdotool key ctrl+v` 已移除：Wayland 下按键会落到别的窗口）
- [x] 失焦自动关闭（轮询 `is_window_active`，带 500ms 宽限，从未激活过则不关）
- [x] 系统托盘图标 + 右键菜单（Open / Clear / Quit）：`ksni`（StatusNotifierItem），菜单点击复用 IPC 命令通道
- [x] 托盘菜单顶部放最近 5 条历史（点一条直接复制）：托盘持有一条只读 SQLite 连接，`Store::recent(5)`，点击发 `copy:<id>`
- [x] 托盘中键单击 → 直接开面板（`secondary_activate`）。GNOME appindicator 把左键单击固定给菜单、只有双击发 `Activate`，所以一次点击开面板只能走中键
- [ ] Wayland 原生全局快捷键（xdg-desktop-portal GlobalShortcuts）
- [ ] Wayland 弹窗定位/置顶（合成器不允许，需 LayerShell 方案）→ 已用「面板窗口走 XWayland」绕过

## 5. 打包与迁移

- [x] 打包 AppImage：`./appimage/build.sh` → `dist/PasteManager-x86_64.AppImage`（19MB，捆绑 libxcb/libxkbcommon 系列）
- [ ] 从 Electron 版数据库一键迁移（同一 schema，复制 `paste.db` 即可，可加启动参数）
- [x] 应用图标与桌面文件（AppImage 内 `.desktop` + 256px 图标，`StartupWMClass` 对应 app_id）
- [ ] 安装到系统应用菜单（`~/.local/share/applications` + 图标目录）

## 已知取舍 / 待办说明

- GPUI 无窗口 `hide` / `always-on-top` API：面板关闭即销毁（状态在 AppModel 里，重开无感）；置顶靠 WM 提示。
- 当前会话是 Wayland（GNOME）：内置全局快捷键与 xdotool 定位都不生效，已用 `--toggle` 兜底，见 README。
- 图片缩略图在 render 里按需读 blob，条目多时首帧可能变慢，后续加内存缓存。

## 进度日志

- 2026-12-01 托盘菜单加入最近 5 条历史：`spawn_tray` 多持一条只读 `Store`（`Store::recent(n)` 复用 `list` 的查询，`LIMIT -1` 表示不限），菜单每次弹出时读库，标签压成单行最多 40 字、图片补 `MM-DD HH:MM`；点击发 `copy:<id>`，主循环新增该前缀处理，`AppModel::copy_by_id` 同时被面板的复制复用。验证：`cargo test` 7 项通过（新增 `recent_returns_first_rows_in_panel_order`）；`dbusmenu.GetLayout` 返回「5 条历史 + 分隔线 + 打开面板 / 清空历史 + 分隔线 + 退出」，标签与库中前 5 条一致；对第 2 条调 `Event(id, clicked)` 后另起进程用 arboard 读剪贴板，内容正是该条文本。

- 2026-12-01 面板改到右上角：`panel_bounds` 改读 `xprop -root _NET_WORKAREA`（0,32,3840,989）算右上角，删掉「贴在活动窗口底部」的逻辑；因为 gpui 的 Wayland 窗口会把 origin 清零、Mutter 也不听 X11 建窗坐标，所以 ① `Application::with_windowing` 只把 wayland_display 清掉（走 XWayland，剪贴板本来就是 arboard/X11）② 开窗后按 PID 找到窗口再 `xdotool windowmove` 到目标点（`xdotool search` 会把后续参数当搜索模式，必须分两条命令）。验证：实例窗口几何 = `X=3304 Y=48 W=520 H=700`（3840-520-16, 32+16），关闭再开仍落在同一位置。顺手删掉一直没生效的 `xdotool windowstate`（xdotool 无此命令），以及「贴活动窗口底部」的 `active_window_geometry`。

- 2026-12-01 托盘单击行为：查了 GNOME `ubuntu-appindicators` 源码（`indicatorStatusIcon.js` `vfunc_button_press_event`），左键单击 = 延迟双击间隔后 `menu.toggle()`，右键也走同一个 `menu.toggle()`，只有双击才调用 `Activate`——协议层无法区分左右键。因此新增 `PasteTray::secondary_activate`（中键 → `toggle`），顶栏一次点击开面板走中键；双击左键仍然开面板。验证：`cargo check` 通过；运行实例 introspect 确认 `SecondaryActivate` 方法已暴露。

- 2026-11-30 重做面板 UI：520×700、20px 圆角；标题行（标题 + 条数徽标 + 主题/清空/关闭）、大号搜索框、胶囊分段筛选（选中实心 primary）；列表改为 68px 卡片行（左选中竖条、圆角 hover、正文 14px + 时间 12px、缩略图 76×44）；页脚改为 kbd 胶囊提示；空态有副标题。验证：X11 后端实例截图（浅色/深色/含图片行），`cargo build --release` 通过，AppImage 在 Wayland 下启动、托盘注册正常。

- 2026-11-30 移除“点击/Enter 自动粘贴”：删掉 `send_ctrl_v`、`PASTE_DELAY_MS`，`paste()` 改名 `copy_and_close()`（只写剪贴板 + 关窗）。验证：`cargo build` 通过（debug + release），全文无 `xdotool key ctrl+v` 调用。

- 2026-11-30 系统托盘：新增 `ksni` 依赖，`spawn_tray` 注册 StatusNotifierItem（图标取 `appimage/paste-manager-gpui.png` 缩到 64px 转 ARGB32），菜单项「打开面板 / 清空历史 / 退出」通过同一个 mpsc 命令通道驱动；主循环新增 `clear` / `quit` 命令。验证：AppImage 实例以 `org.kde.StatusNotifierItem-<pid>-1` 出现在 `org.kde.StatusNotifierWatcher`，Title/Menu/IconPixmap 可查，`dbusmenu.GetLayout` 返回三项；用临时库经 socket 发 `clear`（4 条 → 0）与 `quit`（进程退出）确认命令通道生效。

- 2026-11-30 打包 AppImage：`appimage/build.sh`（自动下载 appimagetool + type2 runtime，捆绑 6 个非 glibc 库，生成 AppRun）；产物 19MB，实测可挂载启动、`--toggle` 单实例收发正常、捆绑库确实从挂载点加载。
- 2026-11-30 初始化项目与 TODO；完成数据层 + 剪贴板采集 + 主界面 + 热键/定位/粘贴/失焦关闭的初版实现；`cargo test` 5/5 通过，`cargo build` 通过，进程在 Wayland 下可启动、`--toggle` IPC 可用。
