#!/bin/sh
# Install the Rust/GTK4 zterm binary and desktop assets for the current user.
set -eu
project_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
binary="$project_dir/target/release/zterm"
if [ ! -x "$binary" ]; then
    echo 'Build first: cargo build --locked --release -j32' >&2
    exit 1
fi
data_dir="${XDG_DATA_HOME:-$HOME/.local/share}"
bin_dir="$HOME/.local/bin"
icon_root="$data_dir/icons/hicolor"
install -d "$bin_dir" "$data_dir/applications" \
    "$icon_root/scalable/apps" "$icon_root/scalable/actions"
install -m 755 "$binary" "$bin_dir/zterm"
install -m 644 "$project_dir/workbench.svg" "$icon_root/scalable/apps/local.zterm.App.svg"
install -m 644 "$project_dir/assets/icons/hicolor/scalable/actions/"*.svg \
    "$icon_root/scalable/actions/"
cat > "$data_dir/applications/local.zterm.App.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=zTerm
Name[zh_CN]=zTerm
Comment=Terminal and SSH workspace
Exec="$bin_dir/zterm"
Icon=local.zterm.App
Terminal=false
Categories=System;TerminalEmulator;
StartupNotify=true
StartupWMClass=zterm
DESKTOP
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "$icon_root"
fi
printf 'Installed: %s\n' "$bin_dir/zterm"
