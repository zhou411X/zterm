# zTerm Rust

Rust + GTK4/VTE 实现，与仓库根目录的 Python/GTK3 版本并存。运行时不依赖 Python，SSH 仍由系统 OpenSSH 提供，密码仍保存在 libsecret 系统钥匙环。

## 构建与运行

Ubuntu 24.04 系统依赖：

```sh
sudo apt install pkg-config libgtk-4-dev libvte-2.91-gtk4-dev libsecret-1-dev gcc
```

使用 rustup 提供的 Rust 1.85.1（由 `rust-toolchain.toml` 固定），并保留 Cargo.lock：

```sh
cd rust
cargo build --locked --release -j32
./target/release/zterm
GDK_DEBUG=no-portals GDK_BACKEND=x11 GSK_RENDERER=cairo xvfb-run -a cargo test --locked -j32 -- --test-threads=1
```

也可执行 `sh rust/run.sh`。系统 apt 的 Rust 1.75 不满足当前依赖要求。

用户级并行安装：

```sh
sh rust/install.sh
~/.local/bin/zterm-rust
```

该安装提供独立的 “zTerm Rust” 桌面入口，不覆盖已有 `zterm` / `ssh-workbench` 启动器，也不修改系统显示后端。

## 配置与使用

沿用 `${XDG_CONFIG_HOME:-~/.config}/ssh-workbench/servers.json` 和 `appearance.json`，支持旧版本静态 SSH 别名和钥匙环 `org.zterm.Server` / `server` 属性。修改设置会保存到这两个共享配置文件，建议迁移试用期间仅在一个版本中编辑配置。

左侧搜索和选择服务器；最后一个标签右侧的 `+` 新建会话，底栏左侧按钮重新连接当前会话。双行服务器条目显示名称和连接地址，右键提供编辑、移除、复制、文件浏览。拖动服务器或标签可调整顺序。切换服务器保留已有连接。

顶部文件夹按钮展开右侧文件面板，支持文件和目录上传、下载、重命名、新建目录、删除文件或空目录。文件任务在后台串行执行，切换服务器不改变已提交任务的目标。冲突时需选择覆盖、另存为或取消。符号链接不跟随，文件内容经暂存文件完成后再发布。

设置按钮打开非模态外观窗口，提供 14 套终端主题、独立界面主题、字体、颜色、透明度和背景图片；取消恢复保存值。图片在后台解码与模糊，同一背景在会话间共享缓存。

底栏的额度刷新按钮通过已安装的 Codex CLI 查询额度；会检查 PATH、`~/.local/bin/codex` 和 `~/bin/codex`。后台查询不会确认新主机密钥或解锁钥匙环。

快捷键：`Ctrl+Shift+T` 新会话、`Ctrl+Shift+W` 关闭、`Ctrl+Shift+C/V` 复制粘贴、`Alt+1…9` 切换标签、`Ctrl+PageUp/PageDown` 前后标签、`Ctrl++/-/0` 调整或重置字号。

## 验证

单元测试使用隔离临时目录，不访问个人服务器。GUI 测试使用本地文件选择器，`GDK_DEBUG=no-portals` 仅用于测试，不改变正常启动时的桌面集成。SFTP 协议测试使用本机 `/usr/lib/openssh/sftp-server`，无需运行 sshd 或提供用户密钥。构建前可用 `cargo fmt --check` 检查 Rust 格式。

跨主机 SSH、跳板、桌面钥匙环和原生 Wayland 渲染仍需在对应环境实际验证。Rust 实现本身不代表已经获得性能提升；需要同负载测量才能给出性能结论。
