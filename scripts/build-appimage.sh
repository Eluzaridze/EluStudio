#!/usr/bin/env bash
set -euo pipefail

project_dir="$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)"
linuxdeploy="${LINUXDEPLOY:-$(command -v linuxdeploy || true)}"

if [[ -z "$linuxdeploy" || ! -x "$linuxdeploy" ]]; then
    printf 'linuxdeploy is required; set LINUXDEPLOY to its executable path.\n' >&2
    exit 1
fi

cargo build --release --locked --manifest-path "$project_dir/Cargo.toml"

appdir="$project_dir/build/EluStudio.AppDir"
output="$project_dir/EluStudio-x86_64.AppImage"
rm -rf "$appdir"
mkdir -p "$appdir/usr/bin"
install -m755 "$project_dir/target/release/elustudio" "$appdir/usr/bin/elustudio"
install -m755 "$project_dir/data/AppRun" "$appdir/AppRun"
install -m644 "$project_dir/data/io.github.eluzaridze.EluStudio.svg" \
    "$appdir/io.github.eluzaridze.EluStudio.svg"
install -m644 "$project_dir/data/io.github.eluzaridze.EluStudio.png" \
    "$appdir/io.github.eluzaridze.EluStudio.png"

export ARCH=x86_64
export LDAI_OUTPUT="$output"
export APPIMAGE_EXTRACT_AND_RUN=1

"$linuxdeploy" \
    --appdir "$appdir" \
    --executable "$appdir/usr/bin/elustudio" \
    --desktop-file "$project_dir/data/io.github.eluzaridze.EluStudio.desktop" \
    --icon-file "$project_dir/data/io.github.eluzaridze.EluStudio.png" \
    --output appimage

printf 'Built %s\n' "$output"
