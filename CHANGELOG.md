# 更新日志（Changelog）

本文件完整记录 `zterm` 从早期 Python / GTK3 原型（现已归档至 [`zhou411X/ztermpy`](https://github.com/zhou411X/ztermpy)）演进至 **Rust + GTK4 + Libadwaita** 主力版的全部版本变更。

---

## Rust + GTK4 + Libadwaita 阶段（主力 `zterm`）

### v0.6.1（2026-12-30）

- **新增 Codex / AGY / Claude 三路并行额度监控**：
  - 底部状态栏并排展示 `Codex`、`AGY`、`Claude` 三个紧凑圆角胶囊；悬停单个胶囊查看完整已用/剩余百分比与重置倒计时，悬停仪表盘按钮查看汇总，点击任意胶囊或仪表盘按钮即可并行刷新（支持本机与 SSH 远端）。
  - **AGY**：接入 `agy usage --json`，解析 `Gemini Models` 与 `Claude and GPT models` 的 5h / 周剩余额度与 RFC3339 重置时间。
  - **Claude**：接入 `claude -p /usage --output-format json --no-session-persistence`（本地命令、零模型消耗），支持解析订阅 5h / 7d 额度，并在 API 计费/代理模式下明确显示 `Claude API计费`。
  - **Codex**：沿用 `codex app-server` JSON-RPC 协议，优化紧凑与详情排版。
  - 标签页活动徽标新增 `[AGY]` 与 `[CLAUDE]`（与原有 `[CODEX]` 保持一致）。
- **独立非模态设置窗口**：点击右上角齿轮按钮直接打开独立顶层 `adw::Window`（可独立移动、缩放与最小化，不阻塞主终端操作），左侧导航统一整合「字体与配色」「背景效果」「终端」「快捷键」「关于」五页。
- **修复字体选择器重置为首项问题**：针对 Ubuntu 24.04 GTK 4.14 下 `GtkFontDialog` 每次弹窗丢失当前字体的缺陷，实现自定义 Libadwaita 字体选择器，打开时自动选中并滚动定位到当前字体/样式/字号，支持仅看等宽字体筛选与字号微调。
- **完整更新日志**：新增统一 `CHANGELOG.md`，串联 Python 至 Rust 全部演进节点。

### v0.6.0（2026-12-30）

- 正式接入 **Libadwaita 1.5（GTK4）** 现代桌面组件体系，彻底清理全部 GTK 4.10/4.12 弃用警告（零编译警告）。
- 应用框架升级为 `adw::Application`，通过 `adw::StyleManager` 自动同步系统深浅色。
- 标题栏升级为 `adw::HeaderBar` + `adw::WindowTitle`，欢迎页升级为 `adw::StatusPage`，关于弹窗升级为 `adw::AboutDialog`，主窗口接入 `adw::ToastOverlay` 轻量保存反馈。
- 终端与快捷键设置全面重构为 Libadwaita 原生偏好组件（`adw::ToolbarView`、`adw::ViewSwitcher`、`adw::PreferencesGroup`、`adw::SpinRow`、`adw::ActionRow`）。

### v0.5.0（2026-12-30 · Rust 版正式接棒为主力 `zterm`）

- 仓库、deb 包名、可执行文件、进程名（`zterm`）、应用标识（`local.zterm.App`）与桌面入口全面更名为 `zterm`；偏好设置迁移至 `~/.config/zterm/preferences.json`（兼容读取旧版 `zterm-r/preferences.json`）。
- 重命名主题：`Ubuntu 默认` → `Ubuntu`、`浅黄背景黑字` → `浅黄黑字`。
- 新增 **Claude Light / Dark** 及 10 套社区高人气配色（Catppuccin Latte/Frappe/Macchiato/Mocha、Dracula、Kanagawa、Nord、One Dark、Rosé Pine / Dawn），合计 **42 套主题**。
- 参照 Catppuccin 色阶升级 `interface_colors()` 分级表面色体系，补全深/浅色下 GTK4 控件 CSS。
- 内置 29 个统一 **Phosphor Regular `-symbolic.svg`** 图标，覆盖标题栏、侧栏、标签、搜索栏、底栏与 SFTP 面板，自动随主题变色。
- 外观设置全面升级：可视化色卡选择器（搜索 + 全部/浅色/深色筛选）、界面主题实时色点、低对比度提醒、分项重置、无图禁用背景控件、毛玻璃防抖与 16 色 ANSI 预览条。

### v0.4.0（原 `zterm-r`）

- 新增终端搜索按钮与 `Ctrl+Shift+F`，支持滚动历史、当前匹配高亮、前后查找、环绕及忽略大小写。
- 新增滚动缓冲区设置（默认 9999 行，保存后对新旧会话即时生效）并关闭终端响铃。
- 支持自定义快捷键录入、清除、恢复默认与冲突检测；新增关于版本窗口。

### v0.3.0（原 `zterm-r` · 首个 Rust / GTK4 版本）

- 首个独立 **Rust + GTK4 + VTE** 实现，零 Python 运行时依赖，使用系统 OpenSSH 与 `libsecret` 钥匙环，完全兼容原有 `~/.config/ssh-workbench/` 配置。
- 完整实现按服务器分组会话标签、搜索、拖拽排序、服务器增删改复制、SFTP 文件面板（含串行传输队列与冲突处理）、实时背景图片/透明度/毛玻璃预览、30 套内置配色与 Codex 额度查询。

---

## Python + GTK3 历史阶段（现归档为 `ztermpy`）

### v0.2.14（2026-12-30 · Python 最终归档版）

- 项目、deb 包、命令与进程统一更名为 `ztermpy`（[`zhou411X/ztermpy`](https://github.com/zhou411X/ztermpy)），停止后续维护，主力全面迁至 Rust 版 `zterm`。
- 同步 42 套配色、可视化色卡、Catppuccin 表面色阶与 Phosphor 符号图标，作为 Python/GTK3 线路的封存版本。

### v0.2.13（2026-11-18）

- 标题栏重构与分类偏好设置（常规/文字/颜色/背景）；搜索框按标签独立保存查询与大小写状态；Solarized Light/Dark 对齐 VS Code 配色。

### v0.2.12（2026-10-26）

- 修复终端首列字符无法拖选、误触发侧栏宽度调整的问题，并加入逐像素鼠标命中回归测试。

### v0.2.11（2026-10-23）

- 新增终端搜索、9999 行滚动缓冲区、静音响铃以及可编辑快捷键与冲突检查。

### v0.2.10（2026-10-23）

- 新增 16 套本地 Vim 配色（Monokai、Ayu、TokyoNight、NightOwl 等），内置预设增至 30 套。

### v0.2.9

- 优化 VTE 0.76+ 终端底部像素留白对齐，新增「关于 zTerm」弹窗与统一 `VERSION` 文件。

### v0.2.8

- 服务器右键菜单新增「移除服务器」，优化会话与传输任务保护机制。

### v0.2.7

- 新增背景透明度、背景图片、强度与毛玻璃模糊；左右侧栏可折叠；默认原生 Wayland 后端；新增轮转诊断日志；优化 PaperColor ANSI/256 色映射。

### v0.2.6

- 新增右侧 SFTP 文件面板（浏览、上传/下载目录、重命名、新建目录、删除与后台队列）、活动标签与 `[CODEX]` 标记、Gruvbox/PaperColor/Peaksea 主题及 SSH 60s 保活。

### v0.2.5

- 独立服务器添加/编辑窗口、服务器拖拽排序与右键编辑，完善钥匙环密码更新逻辑。

### v0.2.3 – v0.2.4

- 引入终端与界面联动配色（含 GNOME Terminal 预设）、服务器配置与位置标签。

### v0.2.0 – v0.2.2

- 独立 SSH 终端工作台起步，更名为 `zTerm` / `zterm`，统一状态栏与会话标签。
