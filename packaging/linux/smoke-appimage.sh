#!/usr/bin/env bash
set -euo pipefail
image=$(realpath "$1")
version=$(cat VERSION)
revision=${EXPECTED_REVISION:-$(git rev-parse HEAD)}
workspace=$(mktemp -d)
trap 'rm -rf "$workspace"' EXIT
cd "$workspace"
mkdir 'SpoolCut ü relocated'
cp "$image" 'SpoolCut ü relocated/SpoolCut.AppImage'
image="$workspace/SpoolCut ü relocated/SpoolCut.AppImage"
"$image" --appimage-extract >/dev/null
bundle="$workspace/SpoolCut ü payload"
mv "$workspace/squashfs-root" "$bundle"
test "$(cat "$bundle/source-revision.txt")" = "$revision"
test -s "$bundle/Debian-packages.tsv"
test -s "$bundle/runtime-licenses/Alpine-sources.tsv"
test -s "$bundle/FFmpeg-buildconf.txt"
export XDG_DATA_HOME="$workspace/desktop-data"
export XDG_CURRENT_DESKTOP=KDE
test -f "$bundle/plugins/platformthemes/libqxdgdesktopportal.so"
unset QT_QPA_PLATFORMTHEME
env PATH=/usr/bin:/bin "$bundle/AppRun" --cli --version | grep -Fx "SpoolCut $version"
env PATH=/usr/bin:/bin "$bundle/AppRun" --version | grep -Fx "SpoolCut $version"
cli() { env PATH=/usr/bin:/bin "$bundle/AppRun" --cli "$@"; }
media() { env PATH=/usr/bin:/bin LD_LIBRARY_PATH="$bundle/lib" "$bundle/bin/ffmpeg" -nostdin -v error "$@"; }
for video in avc hevc; do
    encoding=(-c:v libx264)
    if [[ $video == hevc ]]; then
        encoding=(-c:v libx265 -tag:v hvc1 -pix_fmt yuv420p10le -x265-params pools=1:frame-threads=1:log-level=error:open-gop=0)
    fi
    source="$workspace/$video ü video.mp4"
    other="$workspace/$video ü video.mkv"
    project="$workspace/$video ü project.spoolcut.json"
    media -f lavfi -i testsrc2=size=320x180:rate=25:duration=2 \
        -f lavfi -i sine=sample_rate=48000:duration=2 "${encoding[@]}" -c:a aac -video_track_timescale 12800 "$source"
    media -i "$source" -map 0 -c copy "$other"
    cli inspect "$source" > mp4.json
    cli inspect "$other" > mkv.json
    python3 - "$source" "$other" "$project" <<'PYJSON'
import json
from pathlib import Path
import sys

a, b, project = map(Path, sys.argv[1:])
inputs = [json.loads(Path(name).read_text()) for name in ("mp4.json", "mkv.json")]
sources = {"a": a.name, "b": b.name}
clips = [
    {"source": name, "in_pts": info["safe_in_pts"][0], "out_pts": info["video_end_pts"]}
    for name, info in zip(sources, inputs, strict=True)
]
project.write_text(json.dumps({"sources": sources, "clips": clips}), encoding="utf-8")
PYJSON
    cli plan "$project"
    for extension in mkv mp4 mov; do
        exported="$workspace/$video ü export.$extension"
        cli export "$project" "$exported"
        media -xerror -i "$exported" -f null -
    done
    for mode in software auto; do
        env QT_DEBUG_PLUGINS=1 PATH=/usr/bin:/bin SPOOLCUT_QT_PREVIEW="$mode" SPOOLCUT_QT_TEST_AUDIO_NULL=1 \
            APPIMAGE_EXTRACT_AND_RUN=1 "$image" --smoke "$source" "$other" > "$workspace/preview.log" 2>&1 || {
                cat "$workspace/preview.log"
                exit 1
            }
        grep -F 'platformthemes/libqxdgdesktopportal.so" loaded library' "$workspace/preview.log"
        case "$mode" in
            software) grep -Fx Software "$workspace/preview.log" ;;
            auto) grep -E '^OpenGL ' "$workspace/preview.log" ;;
        esac
    done
done
# Use the HEVC fixture with its video track copied into a separate,
# deliberately video-only source. Exercise the bundled speed path.
silent="$workspace/video-only.mov"
speed_project="$workspace/speed.spoolcut.json"
speed_output="$workspace/half-speed.mp4"
media -i "$source" -map 0:v:0 -c copy -tag:v hvc1 "$silent"
cli inspect "$silent" > silent.json
python3 - "$speed_project" <<'PYJSON'
import json
from fractions import Fraction
from pathlib import Path
import sys

info = json.loads(Path("silent.json").read_text())
assert not info["audio_codec"]
clip = dict(source="silent", in_pts=info["safe_in_pts"][0],
            out_pts=info["video_end_pts"])
rate = info["nominal_frame_rate"]
target = Fraction(rate["numerator"], 2 * rate["denominator"])
fps = dict(mode="manual", rate=f"{target.numerator}/{target.denominator}")
Path(sys.argv[1]).write_text(json.dumps(dict(sources={"silent": "video-only.mov"}, clips=[clip], timeline_fps=fps)))
PYJSON
cli export "$speed_project" "$speed_output"
media -xerror -i "$speed_output" -f null -
env PATH=/usr/bin:/bin LD_LIBRARY_PATH="$bundle/lib" "$bundle/bin/ffprobe" -v error \
    -show_entries format=duration -of default=nw=1:nk=1 "$speed_output" | grep -Fx 4.000000
launcher="$XDG_DATA_HOME/applications/io.github.bugrakoc.SpoolCut.desktop"
desktop-file-validate "$launcher"
grep -Fx 'Name=SpoolCut' "$launcher"
grep -Fx "$(printf 'Exec="%s" %%F' "$image")" "$launcher"
test -s "$XDG_DATA_HOME/icons/hicolor/256x256/apps/io.github.bugrakoc.SpoolCut.png"
