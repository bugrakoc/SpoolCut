# SpoolCut roadmap

SpoolCut is a desktop and command-line tool for cutting and joining
compatible footage without re-encoding. Keep Fedora and Wayland first-class
alongside Windows 11 x86-64. Keep media indexing, project persistence, and
export planning in the shared core.

## 0.3.0 C++/Qt transition

- [x] Port safe-cut indexing, stream compatibility, project JSON and
  verified MKV export to the C++ core.
- [x] Port the gapless timeline, media bin, project editing and preview
  to Qt Widgets with libmpv.
- [x] Use CMake for the production desktop and CLI. Keep the exact
  Rust/GTK baseline available in Git for differential testing.
- [x] Record Fedora KDE and Windows 11 acceptance for the 0.2.2 test build.
- [x] Verify the final candidate in CI and record maintainer acceptance.
- [x] Verify the merge on main and publish [0.3.0](https://github.com/bugrakoc/SpoolCut/releases/tag/v0.3.0)
  with matching binary, checksum and corresponding-source archives.

See the [migration roadmap](ROADMAP_CPP_QT.md) and
[verification results](docs/CPP_QT_STATUS.md).

## Next feature update (tentatively 0.5.0)

- [ ] Accept MOV with 24-bit PCM (`pcm_s24le`) alongside existing AAC-LC
  input. Keep cuts aligned to safe video keyframes, trim PCM at sample
  boundaries, and copy the selected PCM samples and video into MKV
  without re-encoding.
- [ ] Allow AAC-LC and PCM sources in the same media bin. Require matching
  codecs and compatible audio settings within a timeline. If adding a
  clip would mix AAC-LC and PCM, name both codecs in the error and keep
  the timeline intact. Validate the same rule at export.
- [ ] Show the audio codec next to the video codec in each media bin item,
  for example `HEVC / PCM 24-bit` or `HEVC / AAC-LC`. Keep the resolution
  and frame rate visible.
- [ ] Verify import, trimming, joins, and export on Fedora and Windows.
  Check that exported PCM samples match the selected source samples,
  that A/V sync is preserved across joins, and that AAC-LC exports and
  existing projects continue to work.

## Follow-up

- Expand accepted media combinations using representative footage and
  regression cases.
- Keep the filesystem, executable lookup and rendering boundaries
  portable for a future macOS implementation.
