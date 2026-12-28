# SpoolCut

<img src="assets/io.github.bugrakoc.SpoolCut.png" alt="SpoolCut icon" width="96" height="96">

SpoolCut is a free, open-source desktop editor for trimming and joining
compatible video. SpoolCut copies compressed video throughout export.
Native-speed mono or stereo AAC defaults to 24-bit PCM with sample-accurate
cuts. Choose Original AAC to copy compressed packets.
SpoolCut focuses on a single, gapless timeline with keyframe-aligned cuts.
Effects, transitions and multitrack compositing are outside that workflow.

**Latest stable release: [SpoolCut 0.12.0](https://github.com/bugrakoc/SpoolCut/releases/tag/v0.12.0)**.
Available for Linux x86-64 and Windows 11 x86-64.

This guide describes 0.13.5 development based on 1.0.0-rc.4.
The stable download has different audio defaults and export controls.
See the [stable guide](https://github.com/bugrakoc/SpoolCut/blob/v0.12.0/README.md)
for that build.

[Export controls](#export-productivity) let you check destinations, queue jobs and save verification reports.

## Features

- Automatic recovery snapshots for unsaved work, recent projects and a navigable undo history.
- Magnetic timeline: drag clips to insert or reorder them, ripple-trim
  clip edges, snap to safe cut boundaries and see live displacement.
  The timeline stays gapless; Escape cancels a gesture and completed
  gestures can be undone in one step.
- Multi-clip selection and group moves for contiguous or disjoint clips,
  with live previews and linked Media Bin and timeline highlighting.
- Named, colored timeline markers saved with the project, static join
  inspection, J/K/L shuttle controls and customizable keyboard shortcuts.
- Timeline video thumbnails, optional audio waveforms, audio level meters
  and optional decorative animations.
- Lossless trimming and joining of compatible H.264 and HEVC footage,
  including supported AAC-LC and 24-bit little-endian PCM audio.
- Automatic or fixed timeline frame rate presets through 240 fps for
  eligible footage, verified CFR/VFR timing and
  eligible speed changes from 0.4× to 2× with original video packets.
- Export Settings with a resolution, frame rate, codec and duration summary,
  plus compatible MKV, MP4 and MOV choices and reasons for disabled formats.
- Ordered multi-file and recursive folder import, compatibility inspection,
  reviewed bulk relinking and a bounded persistent inspection cache.
- JSON project files with Save As, undo/redo, timeline clipboard shortcuts,
  source relinking, Reveal file location and command-line inspection,
  planning and export.
- Independent staged-output verification and safe rejection of unsupported
  media or timing combinations.

See the [0.12.0 release notes](docs/RELEASE_NOTES_0.12.0.md) for changes,
qualification evidence and known limitations, and the
[project roadmap](ROADMAP.md) for future development.

> **Help test SpoolCut.** A five-minute run with two short clips helps
> us check more hardware and recording formats. Successful and partial
> results are welcome. See the [testing guide](docs/TESTING.md) and
> [compatibility matrix](docs/COMPATIBILITY.md).

## Download and run

| Platform | SpoolCut 0.12.0 | SHA-256 checksum |
| --- | --- | --- |
| Linux x86-64 | [AppImage](https://github.com/bugrakoc/SpoolCut/releases/download/v0.12.0/SpoolCut-0.12.0-Linux-x86_64.AppImage) | [SHA-256](https://github.com/bugrakoc/SpoolCut/releases/download/v0.12.0/SpoolCut-0.12.0-Linux-x86_64.AppImage.sha256) |
| Windows 11 x86-64 | [Portable ZIP](https://github.com/bugrakoc/SpoolCut/releases/download/v0.12.0/SpoolCut-0.12.0-Windows-x86_64.zip) | [SHA-256](https://github.com/bugrakoc/SpoolCut/releases/download/v0.12.0/SpoolCut-0.12.0-Windows-x86_64.zip.sha256) |

Both packages include libmpv, FFmpeg and FFprobe. Matching source archives
and their checksums are available on the
[release page](https://github.com/bugrakoc/SpoolCut/releases/tag/v0.12.0).
For future versions, see the [latest release](https://github.com/bugrakoc/SpoolCut/releases/latest).

**Linux:** Make the downloaded AppImage executable and launch it:

```sh
chmod +x SpoolCut-0.12.0-Linux-x86_64.AppImage
./SpoolCut-0.12.0-Linux-x86_64.AppImage
```

If FUSE is unavailable, launch with `--appimage-extract-and-run`.
The AppImage is built on Debian 13; see the
[compatibility matrix](docs/COMPATIBILITY.md) for observed host and renderer results.

**Windows:** Extract the complete ZIP and open `SpoolCut/bin/SpoolCut.exe`.
No separate installation of libmpv, FFmpeg or FFprobe is required.

See the [changelog](CHANGELOG.md) for release history.

SpoolCut uses libmpv for preview with CPU decoding. On Windows, it can
fall back to bundled Mesa if system OpenGL is unsupported. To select
software video preview on Linux, run the AppImage as follows.

```sh
# Replace 0.12.0 with the version of the downloaded AppImage.
SPOOLCUT_EGUI_VIDEO=software ./SpoolCut-0.12.0-Linux-x86_64.AppImage
```

**Help → System Information** shows the active renderer. See
[rendering and diagnostics](docs/BUILD.md#rendering-and-diagnostics)
for the available renderer settings.

## Media management

Choose **File → Import order** for ascending or descending filename order.
Select multiple files or use **Import Folder** to scan nested MKV, MP4
and MOV files. The picker keeps successful imports and lists failures.
Cancelling before installation leaves the bin unchanged. Drag-and-drop
still rejects a batch on inspection errors.

Hover over a bin row for its current timeline assessment. Select it and
choose **Inspect compatibility** for the reference streams and timing.
Use **File → Find Missing Media** to search a moved folder, review exact
filenames and choose between duplicate matches. Uncheck a proposed
match with **Leave unresolved**. Use individual **Relink** for renamed files.

Click a marker name to seek. Use the adjacent pencil icon to rename it.
The scrollbar shows the visible span and the red playhead across the
whole timeline. **Help → About SpoolCut** shows the running version.

## Edit and export

1. Import MKV, MP4 or MOV files. Drag a bin item to the timeline or double-click
   it to append it. Drag clip bodies to reorder them and drag their edges to
   trim. Magnetic insertion and ripple trimming show the proposed
   arrangement before committing the edit; Escape cancels the gesture.
   SpoolCut keeps the timeline gapless. Use Ctrl or Shift to select
   multiple clips and move them as a group. Timeline thumbnails help
   identify the footage.
2. Click the ruler to jump to a safe keyframe or drag the ruler to scrub by
   frame. Scroll to pan, use **−**, **+**, or Ctrl+scroll to zoom, and click
   **Fit** to show the whole sequence.
3. Press **S** to split at a safe boundary near the playhead. Use **Space**
   to play and pause, and **←** or **→** to jump between safe keyframes.
   **Alt+←** and **Alt+→** jump between clip starts. Use **J**, **K** and
   **L** for reverse playback, stop/pause and forward playback. Press **M**
   to add a named, colored marker; markers are available in a collapsible
   list and saved with the project. Static join inspection helps review
   clip boundaries. Select clips to cut or copy them. Paste inserts at the
   boundary nearest the playhead. Use Ctrl+Z to undo and Ctrl+Shift+Z to
   redo. These are default shortcuts and can be customized.
4. Save your sequence as a SpoolCut JSON project. Use **Save As** to work
   on a separate project file. Right-click a Media Bin item and choose
   **Reveal file location** to find its source. If a source moves, select
   it in the bin and choose **Relink source**. SpoolCut checks the existing
   cuts against the replacement before restoring playback. Detected source
   replacements also require explicit relinking, including after reopening
   a project saved with a source-change marker.
5. Choose **Export** and select MKV, MP4 or MOV. MKV is the default.
   Enter the destination, review the automatic checks and click **Export**.

### Timeline display and saved position

Ruler labels and export duration show minutes, seconds and hundredths,
adding hours from one hour onward. Zoom in to see keyframe lines when
any visible pair is less than six display points apart. Navigation and
safe cuts still use every verified boundary.

Saving records the timeline playhead as a rational number of seconds.
Moving it alone does not mark the project modified. Older projects open
at zero. Use Save As to keep a copy for older builds that reject new fields.

<a id="export-productivity-in-0120"></a>

### Export productivity

Enter an absolute output path with the selected extension or use **Browse…**.
Choose a new name in an existing directory. Automatic preflight checks each file,
including the muxer, stream policy, cuts, destination and available space.
Checks repeat automatically after settings change. Estimates include retained
media and an allowance for container headers and packet indexes.
The worker can stream video into one staged MP4, MOV or MKV, including
fixed-rate retiming, supported variable timing and MKV chapters. The same
audio and codec compatibility checks apply. Native timelines without
complete decode timestamps may still require temporary segments.
**Output** estimates the file you keep. **Peak** estimates the space
needed while that file is being made. The staged file becomes the output,
so streaming jobs count video once. Peak includes the audio files in use
at the same time, plus segments when the older export path needs them.

SpoolCut checks queue order separately on each destination filesystem.
Earlier files keep their output space and release their scratch space.
**Export** runs ahead of waiting jobs, while **Add to queue** runs after
them. If only one order fits, only that action is available. Editing a
pending job checks it in place. Free space can change, so the worker
checks again before writing media and never replaces an existing output.

- **Timeline** writes one file. **Each clip** writes the edited intervals in
  order. **Each chapter** includes the opening interval from zero and starts
  another file at each subsequent marker. Use exact safe cuts or clip joins.
  Unsafe positions stop preflight without snapping. Both individual modes
  turn `film.mkv` into `film-001.mkv`, `film-002.mkv` and so on. Replacement
  audio requires a single timeline export.
- Title, author and description use the container title, artist and comment
  fields. **Embed markers as chapters** is available for MKV and MKA.
  Each marker starts a chapter that ends at the next marker or file
  end. Positions must precede the timeline end and chapter endpoints must
  be exactly representable in nanoseconds. Individual files use local times
  for the markers they contain. Embedding alone does not cut the video.
- **Export** runs the current batch. **Add to queue** holds a snapshot.
  Close the queue window to open another project and add more jobs.
  **Queue** beside Export shows the number of outstanding files.
  Choose **Edit** to revise a pending file using its captured timeline.
  **Save changes** replaces that row. **Cancel** keeps the original.
  **Run queue** processes files in order. The bar gives each file equal weight
  and estimates progress during copying, joining and verification. The counts
  track processed files and verified publications separately. A failed file leaves later jobs
  eligible to run. **Cancel current and pause** stops the active job and keeps
  unstarted jobs. Previously
  published files remain intact. Waiting jobs and reports last until exit.
- **Save reports…** saves a text record to a new file. Successful reports
  distinguish measured file size from estimates and list the checks for
  copied packets or samples. Explicitly encoded PCM is verified against the
  rendered track. These checks do not evaluate perceptual quality or certify
  playback on a particular player. Review local paths and tags before sharing.

### Supported footage

| Timeline streams | MKV export | MP4 export | MOV export |
| --- | --- | --- | --- |
| Compatible video-only H.264 or HEVC | Yes | Yes | Yes |
| H.264 or HEVC with AAC-LC | PCM or Original AAC | Original AAC | PCM or Original AAC |
| H.264 or HEVC with 24-bit little-endian PCM | Yes | Disabled | Yes |

- Import one H.264 (`avc1` or `avc3`) or HEVC (`hvc1` or `hev1`)
  video track. Each source needs complete AVC/HEVC decoder configuration
  and must keep its parameter sets out of the video packets. Audio-backed
  sources also have one AAC-LC or mono/stereo 24-bit little-endian PCM track. Extra tracks such as
  subtitles and timecode are omitted. Additional audio tracks and stream
  side data such as display rotation are unsupported.
- The media bin shows both codecs, resolution and source frame rate. Compatible MKV, MP4 and MOV clips can
  share a timeline. The video decoder configuration and display properties
  and the audio codec, sample rate and channel layout must match.
- Video cuts use closed IDRs that partition presentation order. The out
  point is exclusive. SpoolCut rejects cuts with ambiguous timing, corrupt
  packets or unsupported priming or padding. Audio copy also checks coverage.
- Original AAC keeps complete AAC-LC frames within each clip, so small gaps
  can occur where cuts fall between AAC frames. PCM cuts use sample boundaries
  and the exact sample bytes are preserved. SpoolCut rejects PCM joins that
  would introduce a sample gap or overlap. Matroska timestamps have
  millisecond precision in the tested muxer.
- SpoolCut verifies the staged output before publication and preserves
  existing destinations. Allow space for the staged clips and joined file.
  Linux requires hard-link support in the destination folder. Windows uses
  a same-volume rename with replacement disabled.

### Timeline frame rate

**Automatic** uses the nominal frame rate of the first clip added to the
timeline. Importing footage into the media bin leaves the rate unassigned.
Pick an exact fixed-rate preset in the timeline toolbar to set it manually;
common rates up to 240 fps are available for eligible footage. An empty
timeline resets automatic selection and keeps a manual selection.
Changing the rate of a populated timeline requires confirmation and can
be undone. The original source cuts and marker frame positions are preserved.

Compatible footage can conform to the timeline at an exact
speed from 0.4× to 2×, inclusive. A 60 fps clip plays at 0.4× on a 24 fps
timeline, and a 25 fps clip plays at 1.2× on a 30 fps timeline.
Retimed clips show both nominal rates and their speed. The tooltip gives
the exact fractions. Compatible VFR and short boundary intervals scale
with the playback speed and produce variable-timing output. Export can raise the codec level or HEVC tier when the selected
pictures and their output timing fit the new limits. Compressed pictures
stay byte-identical. A promotion can raise playback-device requirements.
See [Timeline timing and compatibility](docs/LOSSLESS_SPEED.md).

### Audio and stream selection

Use **Import** beside **Media Bin** or press Ctrl+O. The timeline shows
source peaks at the edited speed. The meters display input levels at the
playhead in dBFS before monitor gain. The waveform and meters share a
background cache. Long views can show partial detail while loading.
Drag the top edge of the timeline to enlarge the waveform below the
thumbnails. Waveform visibility can be toggled and the setting is retained.
The speed appears first in each clip label.

Left-click or right-click a bin entry to highlight its timeline instances. **Delete** in the
bin removes the project entry and asks for confirmation if any clips
refer to it. On the timeline, **Delete** or right-click → **Remove**
removes the selected group or the targeted individual clip. You can undo either action. Original files stay
on disk. **File → Exit** and window close prompt before discarding edits.

You can change export settings while SpoolCut checks the files and destination.
Container choices and the filename extension follow the selected streams.
**Export**, **Add to queue** and **Save changes** become available once the
current settings pass. Editing the title, author or description updates the
estimated sizes locally. Each field accepts one line of up to 4096 UTF-8 bytes.

In **Export Settings**, choose **Video + Audio**, **Video only** or
**Audio only**. For eligible native-speed AAC, both outputs with audio
offer **Decode to 24-bit PCM** (the default) and **Original AAC**.
Video with decoded PCM defaults to MKV and also supports MOV. Use
**Original AAC** to retain compressed packets in MKV, MOV
or MP4. Complete-packet cuts can leave gaps that players and editors
handle differently. Changing the container keeps the audio policy. If any clip is retimed, the default is **Video only**. Choose
**Video + Audio** and select a pitch option to keep the retimed audio. The editor shows
these pitch options only for retimed timelines with source audio. Silent timelines
default to video only. At any speed, select **Video + Audio** to
use **Replace audio with external 24-bit PCM**. The track must match
the timeline duration exactly. Changing the timeline rate resets the choice. CLI video exports use the same native AAC default.

| Selection | CLI option | Output |
| --- | --- | --- |
| Video + Audio → Decode to 24-bit PCM | Default for eligible AAC or `--pcm` | Video and source-rate PCM in MKV or MOV |
| Video + Audio with original streams | `--copy` | Original AAC, direct PCM or video without audio |
| Video only | `--video-only` | Original pictures in MKV, MOV or MP4 |
| Audio only with original audio | `--audio-only` | Native-speed AAC-LC in M4A or MKA, or 24-bit PCM in WAV or MKA |
| Audio only → Decode to 24-bit PCM | `--audio-only-pcm` | Native-speed AAC-LC decoded to a 24-bit WAV at the source sample rate |
| Encode audio, pitch follows speed | `--encode-pcm` | Video and 48 kHz 24-bit PCM in MKV or MOV |
| Encode audio, preserve pitch | `--encode-pcm-preserve-pitch` | Same format with tempo processing |
| Replace audio | `--replace PATH` | Video and exact-length 24-bit PCM in MKV or MOV |

For a lossless AAC copy, choose **Audio only** and **Original AAC**. Export Settings updates the filename
extension when you switch formats. Use Matroska Audio (MKA) to include
chapters. Raw AAC cannot preserve gaps between packets, and MP3 would
require re-encoding. Existing CLI exports to MKV, MOV and AAC in MP4
remain supported.

Use **Audio only → Decode to 24-bit PCM** to edit AAC audio in a PCM
workflow. SpoolCut decodes each selected interval to its sample boundaries,
keeps the source mono or stereo layout and verifies the rendered samples
before saving. Conversion cannot recover detail lost during AAC compression.
PCM files are larger. Rendering uses the original decoder context, includes
samples from packets crossing cuts and fills verified missing coverage with
silence. Allow temporary space for the rendered track and the largest
decoded source audio track. Audio-only exports stage no video files.
For an existing 24-bit PCM stream, choose **Audio only** and WAV.

**Smooth audio cuts** appears only for native AAC rendered to PCM and is off by default.
To enable it, append `--smooth-audio-cuts` to the CLI command or select the checkbox.
This changes samples with 5 ms half-cosine fades on each side of a cut.
Fades shorten on short clips and skip continuous splits of the same source.
Export boundaries and duration stay unchanged. Copy modes never apply fades.

To change speed with source audio, select an encoding option. SpoolCut
retains mono or stereo channels and fits each filter tail to the clip sample
count by trimming or padding. Pitch preservation uses FFmpeg's atempo filter.
The other mode resamples at the playback ratio. Project files store the
timeline rate and original cuts. Export choices apply only to the current
export. Preview continues to use the original source audio.

For replacement, supply one audio-only file such as a WAV with signed
24-bit little-endian PCM, mono or stereo, at 8–192 kHz. Its first sample
must be at zero and its sample count must equal the edited duration times
the sample rate exactly. Correct any mismatch in your audio editor.
SpoolCut verifies sample bytes and does not stretch or fit replacement audio.
Allow extra temporary disk space for uncompressed audio.


### Project management

New projects use `.spoolcut` with the existing JSON schema. Open also accepts
legacy `.spoolcut.json` files. **Save** keeps the associated filename.
**Save As** and CLI `save-as` add the new extension when needed and refuse
to overwrite an existing file. No system file association is installed.

**File → Recent Projects** remembers up to ten paths. Choose **Locate**
for a missing file or **Forget** to remove its entry. **Edit → Undo History**
shows retained states. Selecting one applies the corresponding undo or redo
steps. Making a new edit from an earlier state clears the redo branch.

Every minute the editor checks for unsaved changes, including in untitled
projects. It keeps one atomic snapshot per active dirty project in the
application data directory. After an interruption, choose **Restore** to
open an unsaved copy, **Discard** to delete that snapshot, or **Decide later**
to keep it under **File → Recover Projects**. Relink missing sources before
exporting. Save a restored project under a new name. Discarding changes on
exit also removes the active snapshot.

Ten recovery slots are shared across running editors and interrupted sessions.
If all are occupied, autosave pauses for new sessions until a slot is free.
Hover over **Recovery warning** for details. Changes since the last successful
snapshot may be lost in a crash.

## Current limitations

SpoolCut is designed for compatible footage, not general-purpose transcoding
or multitrack editing. Source In/Out selection before insertion is not yet
available; some sources with safe subintervals may therefore be rejected.
Projects containing new recovery fields may
not open in older versions. Long-GOP reverse preview can be uneven and
stalled on the tested 4K HEVC footage. Windows VM qualification covered media management and export; native hardware,
physical audio and real-camera 240 fps export remain incompletely verified. Legacy GPU,
broad real-camera VFR and mixed-DPI coverage also remain limited.
See the [compatibility matrix](docs/COMPATIBILITY.md) for details.

## Command line

Use `target/release/spoolcut` from a root-level Rust build,
launch the AppImage with `--cli` on
Linux, or run `SpoolCut/bin/spoolcut-cli.exe` on Windows.

```sh
spoolcut inspect camera-a.mp4
spoolcut inspect camera-b.mkv
spoolcut save-as old.spoolcut.json timeline.spoolcut
spoolcut plan timeline.spoolcut
spoolcut export timeline.spoolcut output.mkv
spoolcut export timeline.spoolcut original.mp4 --copy
spoolcut export timeline.spoolcut smooth.mov --pcm --smooth-audio-cuts
spoolcut export timeline.spoolcut soundtrack.m4a --audio-only
spoolcut export timeline.spoolcut soundtrack.wav --audio-only-pcm
spoolcut export timeline.spoolcut retimed.mov --encode-pcm-preserve-pitch
spoolcut export timeline.spoolcut mastered.mkv --replace mix.wav
```

The `plan` command describes whole-packet stream copy. A selection with
insufficient complete AAC packets can still be eligible for rendered PCM.

A project stores the timeline rate as a rational value and each clip's
cut boundaries as integer PTS in its source's video time base. Relative
paths resolve from the project directory. Use the integer cut points
from `inspect`. The PTS below are examples.

```json
{
  "timeline_fps": {"mode": "manual", "rate": "30000/1001"},
  "sources": {"a": "camera-a.mp4", "b": "camera-b.mp4"},
  "clips": [
    {"source": "a", "in_pts": 0, "out_pts": 8192},
    {"source": "b", "in_pts": 8192, "out_pts": 16384}
  ]
}
```

`inspect` reports the source timing classification, nominal FPS when
identified, and the measured average FPS when available. `plan` reports the
fixed timeline FPS, time in microseconds, playback ratio for each clip and
PCM sample ranges when present. The output suffix selects the container. Use `.mkv`, `.mp4` or
`.mov` for video and `.m4a`, `.wav` or `.mka` for audio only. The CLI uses the editor's compatibility rules. Press Ctrl+C to cancel. SpoolCut looks for FFmpeg and ffprobe alongside the executable and
then on PATH. Set `SPOOLCUT_FFMPEG` and `SPOOLCUT_FFPROBE` to use specific
executables.

## Build and test

The active implementation on `main` uses Rust + egui, libmpv, FFmpeg
and FFprobe. Build from the repository root using the pinned Rust toolchain,
libmpv client API 2.3+, FFmpeg and FFprobe with the required codecs. See the [Rust build guide](docs/BUILD.md)
for platform dependencies, renderer settings and parity tests.

```sh
cargo fmt --all --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo test --no-default-features --locked
cargo build --release --locked
```

Run `cargo run --release --locked -p spoolcut-desktop` after building the workspace. The built GUI
is `target/release/spoolcut-desktop` (with `.exe` on Windows). The CLI is
`target/release/spoolcut`. `Cargo.toml` is the application version source.
Keep the matching `spoolcut-export` executable beside both programs. Each active
export runs in a separate process. The shared Python regression suite is `tests/stream_copy.py`.

## Reports and privacy

Share successful, partial or unsuccessful compatibility results through
the [testing guide](docs/TESTING.md#submit-a-compatibility-report).
File reproducible problems in [GitHub Issues](https://github.com/bugrakoc/SpoolCut/issues/new/choose).
The [contributor guide](CONTRIBUTING.md) explains what helps a report.

SpoolCut has no automatic telemetry. **Help → System Information** reads
local diagnostic details you can copy and share voluntarily. See the
[privacy practices](docs/PRIVACY.md).

## License and sources

SpoolCut is distributed under [GPLv3](LICENSE). The matching Linux and
Windows source archives include the exact SpoolCut revision, third-party
package inventories and corresponding source and build recipes. Binary
packages include notices and a source revision. Download the matching
archive from the same release and keep it available when redistributing
a binary. See the [packaging guide](docs/PACKAGING.md)
and [current packaging workflow](.github/workflows/rust.yml).
