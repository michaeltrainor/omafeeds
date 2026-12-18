#!/bin/bash
set -euo pipefail

src_dir="$(cd "$(dirname "$0")" && pwd)"
plugins_dir="${XDG_CONFIG_HOME:-$HOME/.config}/omarchy/plugins"
target_dir="$plugins_dir/mtd3v.omafeeds"
legacy_dir="$plugins_dir/mtd3v.omafeed"

if [ -d "$legacy_dir" ]; then
  rm -rf "$legacy_dir"
fi

mkdir -p "$plugins_dir"
stage_dir="$(mktemp -d "${plugins_dir}/.mtd3v.omafeeds.XXXXXX")"
cleanup() { rm -rf "$stage_dir"; }
trap cleanup EXIT

mkdir -p "$stage_dir/i18n"
cp "$src_dir/manifest.json" "$stage_dir/"
cp "$src_dir/BarWidget.qml" "$stage_dir/"
cp "$src_dir/BriefModel.js" "$stage_dir/"
cp "$src_dir/PlainText.qml" "$stage_dir/"
cp "$src_dir/i18n/"*.json "$stage_dir/i18n/"

rm -rf "$target_dir"
mv "$stage_dir" "$target_dir"
trap - EXIT

echo "Installed plugin to $target_dir"
if command -v omarchy >/dev/null 2>&1; then
  omarchy plugin validate "$target_dir"
  echo "Validated! Enable and add to bar with:"
  echo "  omarchy plugin enable mtd3v.omafeeds && omarchy bar put mtd3v.omafeeds --section right"
fi
