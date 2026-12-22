#!/usr/bin/env bash
set -euo pipefail

project_dir="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
cargo build --release --locked --manifest-path "$project_dir/Cargo.toml"

install -Dm755 "$project_dir/target/release/elustudio" "$HOME/.local/bin/.elustudio.tmp"
mv -f "$HOME/.local/bin/.elustudio.tmp" "$HOME/.local/bin/elustudio"
install -Dm644 \
    "$project_dir/data/io.github.eluzaridze.EluStudio.desktop" \
    "$HOME/.local/share/applications/io.github.eluzaridze.EluStudio.desktop"
sed -i "s|^Exec=elustudio$|Exec=$HOME/.local/bin/elustudio|" \
    "$HOME/.local/share/applications/io.github.eluzaridze.EluStudio.desktop"
install -Dm644 \
    "$project_dir/data/io.github.eluzaridze.EluStudio.svg" \
    "$HOME/.local/share/icons/hicolor/scalable/apps/io.github.eluzaridze.EluStudio.svg"
install -Dm644 \
    "$project_dir/data/io.github.eluzaridze.EluStudio.png" \
    "$HOME/.local/share/icons/hicolor/256x256/apps/io.github.eluzaridze.EluStudio.png"

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$HOME/.local/share/applications" >/dev/null
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t "$HOME/.local/share/icons/hicolor" >/dev/null 2>&1 || true
fi

printf 'EluStudio installed. Launch it from the app menu or run ~/.local/bin/elustudio.\n'
