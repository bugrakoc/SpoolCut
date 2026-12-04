# Reproducing the egui V2 evaluation

The V1 binaries and fixtures are identified in the [V2 report](../PROTOTYPE_V2_REPORT.md).
The [V1 reproduction guide](../prototype-evidence/REPRODUCE.md) explains
the desktop harness, fit geometry, fixture provenance and export checks.
Keep extracted packages and large raw logs in the local work and dist
directories. This directory tracks representative raw CSV, JSON and text.

From `prototypes/egui`, use a codec-enabled FFmpeg/FFprobe, two Cargo jobs
and isolated desktop sessions. Existing project-local Xvfb and xdotool
binaries can be passed via `XVFB` and `--xdotool`. Set the latter to an
absolute path if running the test from a different directory.

```sh
export CARGO_BUILD_JOBS=2 LP_NUM_THREADS=2
cargo fmt --all --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo clippy --all-targets --no-default-features --locked -- -D warnings
cargo test --no-default-features --locked
cargo build --release --locked
python3 scripts/verify-fixtures.py /path/to/egui-v2/AppRun fixtures \
  --baseline /path/to/qt/AppRun
python3 scripts/verify-packaged-export.py /path/to/SpoolCut-V2.AppImage

scripts/isolated-x11.sh env SPOOLCUT_EGUI_GUI=software SPOOLCUT_EGUI_VIDEO=software \
  /path/to/egui-v2/AppRun --smoke "$PWD/fixtures"
scripts/isolated-x11.sh python3 scripts/verify-package-keyboard.py \
  /path/to/egui-v2 fixtures
scripts/isolated-x11.sh python3 scripts/profile-linux.py /path/to/egui-v2/AppRun \
  fixtures/bench-1080p-avc-aac.mp4 work/v2/short-profile
scripts/isolated-x11.sh python3 ../../docs/prototype-v2-evidence/native-response.py \
  /path/to/egui-v2/AppRun fixtures/vfr-avc.mp4 fixtures/bench-1080p-avc-aac.mp4 \
  work/v2/native-response
scripts/isolated-x11.sh python3 ../../docs/prototype-v2-evidence/soak.py \
  /path/to/egui-v2/AppRun fixtures/shared-soak.spoolcut.json work/v2/soak
```

Use the checked-in shared soak project next to its source. The X11
resource sampler checks the process tree and the visible picture about
once per second. Snapshot PSS in `profile-linux.py` is for the editor
process and attributable by mapping path. The CSV resource samples use
the entire process tree. Keep the same CPU video, Mesa thread count,
client geometry and media checksum when comparing revisions.

For a profile and configuration experiment, use the same executable and
display session for both runs. Hardware selector examples use
`DRI_PRIME=pci-0000_00_02_0` for Intel and
`DRI_PRIME=pci-0000_01_00_0` for Nouveau on the evaluation machine.

```sh
dbus-run-session -- scripts/isolated-wayland.sh env \
  SPOOLCUT_EGUI_GUI=opengl SPOOLCUT_EGUI_VIDEO=opengl \
  /path/to/egui-v2/AppRun --benchmark "$PWD/fixtures/bench-4k-hevc-pcm.mov" 9 2
dbus-run-session -- scripts/isolated-wayland.sh env \
  SPOOLCUT_EGUI_GUI=opengl SPOOLCUT_EGUI_VIDEO=opengl SPOOLCUT_EGUI_BENCHMARK_FAST=1 \
  /path/to/egui-v2/AppRun --benchmark "$PWD/fixtures/bench-4k-hevc-pcm.mov" 9 2
cargo build --release --features allocation-profile --locked
```

Run the allocation build with the distribution's codec-enabled libmpv,
FFmpeg and FFprobe in the measured process. The feature instruments Rust's
system allocator and retains the native libraries' ordinary allocators.
The observed CPU scopes are synchronous calls and UI passes. The visual
samples and libmpv counters have different clocks and cannot recover exact
presented-frame timestamps.

Use the [V2 workflow](../../.github/workflows/rust-egui-prototype-v2.yml)
for the Linux and MSVC package recipes. Download all four artifacts for
the exact candidate and check each SHA-256 companion. Package a detached
candidate checkout or a clean candidate branch. The source bundles retain
vendored Cargo input and native source inventory alongside their offline
build instructions.

The final distribution run is `47199069952` at candidate
`30a533c117df8c79de4cc83aa05edf9514bda904`. Download the named artifacts
into separate directories and run `sha256sum -c *.sha256` in each.
Check the extracted `source-revision.txt` in the two binary packages
and corresponding source archives against that candidate. The
[Windows export workflow](../../.github/workflows/rust-egui-v2-package-export.yml)
shows how to use the relocated Windows executable and bundled media
tools to run the shared export verification with a system-only PATH.
