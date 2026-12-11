#!/bin/bash
set -euo pipefail

src_dir="$(cd "$(dirname "$0")" && pwd)"
plugins_dir="${XDG_CONFIG_HOME:-$HOME/.config}/omarchy/plugins"
target_dir="$plugins_dir/mtd3v.omafeeds"
legacy_dir="$plugins_dir/mtd3v.omafeed"

if [ -d "$legacy_dir" ]; then
  rm -rf "$legacy_dir"
fi

rm -rf "$target_dir"
mkdir -p "$target_dir/i18n"

cp "$src_dir/manifest.json" "$target_dir/"
cp "$src_dir/BarWidget.qml" "$target_dir/"
cp "$src_dir/BriefModel.js" "$target_dir/"
cp "$src_dir/PlainText.qml" "$target_dir/"
cp "$src_dir/i18n/"*.json "$target_dir/i18n/"

echo "Installed plugin to $target_dir"
if command -v omarchy >/dev/null 2>&1; then
  omarchy plugin validate "$target_dir"
  echo "Validated! Add to bar with: omarchy bar put mtd3v.omafeeds --section right"
fi
