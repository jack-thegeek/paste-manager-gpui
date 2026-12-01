# Paste Manager · GPUI

用 [GPUI Kit](https://gpui-kit.com/zh-CN/)（Rust）重写的粘贴板管理器，对齐 Electron 版 `../paste-manager` 的功能。
进度与待办见 [TODO.md](TODO.md)。

## 运行

```bash
# Ubuntu / Debian 系统依赖（一次性）
sudo apt-get install -y libfontconfig-dev libfreetype-dev libxkbcommon-dev \
  libxkbcommon-x11-dev libwayland-dev libx11-xcb-dev libxcb1-dev \
  libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev

cargo run --release
```

依赖 `xdotool` 把面板摆到工作区右上角（Mutter 不听客户端建窗坐标），缺失时位置交给窗口管理器：
`sudo apt install xdotool`。

点击条目或按 `Enter` 只做两件事：写入剪贴板 + 关闭面板，粘贴由你自己按 `Ctrl+V`。
（Wayland 下进程自己是 Wayland 客户端，模拟按键会打进别的窗口，所以不做。）

### Wayland（当前桌面）

GNOME/KDE 的 Wayland 会话不允许应用注册全局快捷键，也不允许模拟按键。用系统自定义快捷键调用单实例 IPC：

```bash
# 命令填（路径按实际构建/安装位置）
/home/jackson/workplace/paste-manager-gpui/target/release/paste-manager-gpui --toggle
```

- GNOME：设置 → 键盘 → 键盘快捷键 → 自定义快捷键 → 新增，绑定 `Shift+Ctrl+X`。
- `--toggle` 需要主进程已在运行（登录自启或手动启动一次）。

## 快捷键

| 按键 | 作用 |
|---|---|
| `Shift+Ctrl+X` | 唤出 / 收起面板（全局） |
| `↑` `↓` | 移动选中 |
| `Enter` | 复制并关闭面板 |
| `Ctrl+C` | 仅复制 |
| `P` | 置顶 / 取消置顶 |
| `Del` / `Backspace` | 删除（搜索框聚焦时不生效） |
| `←` `→` | 切换分类 |
| `Esc` | 关闭面板 |

## 系统托盘

常驻状态栏图标（StatusNotifierItem），唤出/收起面板：GNOME 下左键单击是菜单，**双击左键或中键单击**才直接开面板（扩展写死，单击必然走菜单）；右键是菜单：

- 最近 5 条历史（点一条直接写进剪贴板）/ 分隔线 / 打开面板 / 清空历史 / 退出
- 顺序与面板列表前 5 条一致（置顶在前）。托盘自己开一条只读 SQLite 连接，菜单每次弹出时重新取

GNOME 需要 AppIndicator 支持（Ubuntu 默认带 `ubuntu-appindicators` 扩展）；桌面没有 SNI 宿主时托盘自动跳过，只打一行日志，其余功能不受影响。

## 打包 AppImage

```bash
cargo build --release
./appimage/build.sh          # → dist/PasteManager-x86_64.AppImage
```

脚本会自动下载 `appimagetool` 与 type2 runtime（缓存在 `appimage/.tools/`），
把 `libxcb` / `libxkbcommon` 系列一起打进包内，并生成 `AppRun` / `.desktop` / 图标。

运行：

```bash
./dist/PasteManager-x86_64.AppImage            # 前台
./dist/PasteManager-x86_64.AppImage --toggle   # 唤出/收起已运行实例
```

仍然依赖宿主机提供：glibc、Vulkan 驱动、Wayland/X11 客户端库（`libwayland-client`、
`libvulkan`，运行时 dlopen）。换发行版若报缺库，先装这两个再试。

## 数据

- 历史库：`$XDG_DATA_HOME/paste-manager/paste.db`（默认 `~/.local/share/paste-manager/paste.db`），
  表结构与 Electron 版一致，可直接覆盖迁移。
- 可用 `PASTE_MANAGER_DB=/path/to/paste.db` 指定库文件。
- 主题偏好存在同目录的 `theme` 文件。

## 已知限制

- 全局快捷键依赖 X11；Wayland 下需 xdg-desktop-portal GlobalShortcuts（未实现）。
- 面板窗口强制走 XWayland（`Application::with_windowing`）：Wayland 的 toplevel 位置由合成器决定，
  只有 X11 窗口才能被摆到右上角。副作用是输入法走 XIM（ibus/fcitx 都支持），非整数缩放屏可能发虚。
- gpui 没有窗口 `hide` / `always-on-top` API：面板关闭即销毁，置顶只能靠焦点（alt-tab 顺序里会出现）。
