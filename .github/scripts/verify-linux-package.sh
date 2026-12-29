#!/usr/bin/env bash
set -euo pipefail

mode="$1"
root="$2"
cargo_ver="$3"

fail() { echo "Error: $mode: $*" >&2; exit 1; }
file_present() { [[ -f "$1" && -s "$1" ]] || fail "missing or empty file $1"; }
executable() { file_present "$1"; [[ -x "$1" ]] || fail "$1 is not executable"; }
png() {
  file_present "$1"
  [[ "$(od -An -tx1 -N8 "$1" | tr -d '[:space:]')" == 89504e470d0a1a0a ]] || fail "invalid PNG header in $1"
}
version() {
  local name="$1" actual
  shift
  actual="$("$@" --version)" || fail "$* --version failed"
  [[ "$actual" == "$name $cargo_ver" ]] || fail "$* reported '$actual', expected '$name $cargo_ver'"
}

case "$mode" in
  tarball)
    app="$root/app"
    license="$root/LICENSE.txt"
    executable "$root/sharex-launcher"
    png "$root/sharex.png"
    file_present "$root/sharex.desktop"
    ;;
  installed-tarball|system|appimage)
    app="$root/lib/sharex/app"
    license="$root/share/licenses/sharex/LICENSE.txt"
    png "$root/share/icons/hicolor/256x256/apps/sharex.png"
    file_present "$root/share/applications/sharex.desktop"
    if [[ "$mode" == installed-tarball ]]; then
      executable "$app/sharex-launcher"
      app="$app/slot_a"
    elif [[ "$mode" == appimage ]]; then
      appdir="$(dirname "$root")"
      png "$appdir/sharex.png"
      png "$appdir/.DirIcon"
      file_present "$appdir/sharex.desktop"
      executable "$appdir/AppRun"
    fi
    ;;
  *) fail "unknown package type" ;;
esac

for binary in sharex sharex-trigger sharexcli sharex-native-messaging-host; do
  executable "$app/$binary"
done
for asset in libonnxruntime.so libonnxruntime_providers_shared.so libavutil.so.61 \
  libswresample.so.7 libswscale.so.10 libavcodec.so.63 libavformat.so.63 libavfilter.so.12 \
  libgtk4-layer-shell.so.0 host-manifest-chrome.json host-manifest-firefox.json \
  Models/PP-OCRv6_small_{det,rec}/inference.{onnx,yml} \
  Licenses/{FFmpeg_license,ThirdPartyNotices,libjpeg-turbo_license,gtk4-layer-shell_license}.txt \
  Licenses/Microsoft.ML.OnnxRuntime_{license,ThirdPartyNotices}.txt; do
  file_present "$app/$asset"
done
file_present "$license"

if [[ "$mode" == system ]]; then
  [[ ! -e "$app/ffmpeg" && ! -L "$app/ffmpeg" ]] || fail "unexpected bundled FFmpeg executable"
  command -v ffmpeg >/dev/null || fail "system FFmpeg dependency is missing"
else
  executable "$app/ffmpeg"
fi

case "$mode" in
  tarball) ;;
  appimage)
    version sharex "$appdir/AppRun"
    version sharex-trigger "$appdir/AppRun" --trigger
    version sharexcli "$appdir/AppRun" --cli
    "$app/ffmpeg" -version >/dev/null
    ;;
  *)
    version sharex "$root/bin/sharex"
    version sharex-trigger "$root/bin/sharex-trigger"
    version sharexcli "$root/bin/sharexcli"
    if [[ "$mode" == installed-tarball ]]; then
      "$app/ffmpeg" -version >/dev/null
    fi
    ;;
esac
