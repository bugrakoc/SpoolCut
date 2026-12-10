# SpoolCut 0.7.0-rc.2

Status updated on 2026-12-10: corrective implementation committed, hosted
Linux and Windows CI passed, local Linux qualification reported passed,
and manual Windows testing reported passed by the maintainer. Independent
source review completed on 2026-12-06; a narrowly scoped rc.3 is planned.
Not published. The published stable version remains 0.6.1. The maintainer
tested and accepted rc.1 on 2026-12-06; formal rc.2 acceptance is separate.

## Corrective scope

The approved integrated-audit findings are addressed by the corrective
commit [`fdb3743`](https://github.com/bugrakoc/SpoolCut/commit/fdb3743b9e85954a726263847e19ad2cd9438941),
following rc.1 head `ffdda7006e83466a050d53608e6ceee26d3c196d`.
The maintainer authorized the version bump to 0.7.0-rc.2.

| Finding | Implemented change | Targeted regression |
| --- | --- | --- |
| M-01 | Sample tile centers via exact clip-local timeline mapping instead of proportional source PTS. | `samples_conformed_cfr_on_a_quantized_clock` |
| M-02 | Cancel pending decode, disconnect job channel, join worker on shutdown. | `shutdown_cancels_and_joins_an_active_decoder` |
| M-03 | Reuse selected-interval validation at edit commit and project resolution, including relink of current and historical sequences. | `checks_selected_audio_on_open_paste_rate_change_and_relink` |
| M-05 | Check source identity at edit/preview boundaries and on periodic refresh; mark replacements changed and require relink. | `same_path_replacement_requires_explicit_relink_for_edits` and extended Linux timeline script |
| L-01 | Clear pending state after worker disconnection and retry with a bounded delay. | `disconnected_worker_clears_pending_and_restarts_after_backoff` |

All five named Rust regression tests passed on both hosted platforms.
These hosted results are implementation and test evidence, not independent
closure of the audit findings. Additional local desktop qualification is
recorded below. The hosted shutdown test uses a stalled test subprocess
and OS file-lock release; the hosted quantized-CFR test is a unit fixture.
The selected-interval regression exercises short audio coverage; broader
decode-clock and history/recovery paths still warrant focused review.

The existing lossless-only policy, exact source cuts, rational timeline
rates and staged export verification remain required. No additional
feature milestone is authorized by this candidate.

## Hosted qualification

[GitHub Actions run 47636945864](https://github.com/bugrakoc/SpoolCut/actions/runs/47636945864)
passed on Linux and Windows. The PR head was
`fdb3743b9e85954a726263847e19ad2cd9438941`; checkout used temporary merge
commit `af5d1df8716b3f707d611439edf7f7f2b164c8ad`. Both commits have Git tree
`7e5da5f364b91dbdf0f0545fb1e235b78ff9cbbf`. The source contents are
identical, but package source-revision metadata may name the merge commit.

| Check | Linux | Windows |
| --- | --- | --- |
| Formatting and Clippy | Pass | Pass |
| Rust tests (default features) | 42 passed | 41 passed |
| No-default-features Rust tests | 42 passed | Not run |
| All five targeted audit regression tests | Pass | Pass |
| Extended X11 timeline regression | Pass | Not run |
| Relocated package smoke and export | Pass | Pass |
| Shared packaged stream-copy scenarios | Pass | Pass |
| Qt 0.6.0 parity | Pass | Pass |
| Native keyboard/clipboard checks in CI | Pass | Pass |
| Package checksum verification and source archives | Pass | Pass |

The Linux native regression additionally checks preview rejection after
same-path replacement, unchanged committed cuts, and continued relink
requirement after restoring the original source. Hosted Windows clipboard
probe reported success. CI does not replace native hardware acceptance.

## Additional qualification evidence

The [development-laptop report](0.7.0-rc.2-QUALIFICATION.md) for
`fdb3743` records a locked source build on Fedora 45 (legacy Intel
hardware, llvmpipe, software preview, muted audio), 42 Rust tests in
each feature configuration, all 16 synthetic stream-copy scenarios,
POSIX decode-clock fault injection and Qt 0.6.0 parity. It also records
28 independently verified rendered thumbnail colors, native X11
window-manager close during a stalled decoder with child termination,
same-path replacement and Unicode-path KDE relink, native export,
X11 and virtual Wayland preview, original DJI Action 4 trim/join and
round-trip exports, and camera-derived Main 10 retiming. The archived
codec-enabled media runtime was used; the initial system libmpv HEVC
preview attempts timed out. The original report is preserved as supplied;
its local traces were not independently inspected.

On 2026-12-06 the maintainer reported that manual Windows rc.2 testing
passed. This is a maintainer-reported pass, not a detailed test log;
individual cases, environment and artifact verification were not
specified. Do not extrapolate this result to unspecified coverage.
Formal rc.2 acceptance and release approval remain separate.

## Candidate artifacts

| Artifact | GitHub-reported outer archive SHA-256 |
| --- | --- |
| [Linux AppImage artifact](https://github.com/bugrakoc/SpoolCut/actions/runs/47636945864/artifacts/15983110203) | `df135b78be085de512f0bedf4f7bd54440cc45ef1416180477080408b739487d` |
| [Windows portable ZIP artifact](https://github.com/bugrakoc/SpoolCut/actions/runs/47636945864/artifacts/15982857841) | `ef8c52db763ac121d8d0093841ad0c3d5e4b5d570e45e1d821b7254979f163c8` |
| [Linux corresponding sources](https://github.com/bugrakoc/SpoolCut/actions/runs/47636945864/artifacts/15983105252) | `02c1eda1265125465a374db441281a8c5ce1f09cae8db4d04757a96bf2b2947d` |
| [Windows corresponding sources](https://github.com/bugrakoc/SpoolCut/actions/runs/47636945864/artifacts/15982693583) | `9d788ea2c1057bcdcd4b9def4973b172393c68d792d02cb51f4108a488e49ef7` |

Verify downloaded inner-package checksums against their sidecars and
inspect embedded source revision before native qualification. This note
records CI checks and GitHub archive digests, not an independent download
and inspection of the package bytes.

## Independent corrective review

The [independent rc.2 audit](0.7.0-rc.2-INDEPENDENT-AUDIT.md) completed
on 2026-12-06, with the same corrective source as the hosted CI.
It assessed M-01 (thumbnail timing) and L-01 (worker recovery) as
resolved, and M-02 (shutdown), M-03 (edit validation) and M-05 (source
replacement) as partially resolved. No regression in lossless export or
systematic timestamp corruption was demonstrated. New reproduction
conditions were derived from source inspection, not executed during
the audit.

| Finding | Planned disposition |
| --- | --- |
| RC2-M01 — Blocking identity I/O during shutdown | Correct before stable release |
| RC2-M02 — Recovery removal bypasses validation | Correct before stable release |
| RC2-M03 — Playback-boundary identity enforcement | Correct in rc.3 |
| RC2-M04 — Cross-session source identity | Conditional lightweight backward-compatible correction; otherwise document and defer for maintainer review |
| RC2-L01 — Failed legacy cut mutates clipboard | Include contained correction in rc.3; non-blocking |

See the authoritative [roadmap](../ROADMAP.md) for the approved scope and
qualification gates. These are planned changes, not implemented fixes.

## Remaining gates and known limitations

- Complete the targeted rc.3 corrections and independent follow-up;
  establish closure of the partially resolved original findings.
- Preserve successful rc.2 evidence and repeat manual qualification only
  where materially affected. Run normal full automated Linux and Windows
  qualification for the new candidate.
- Confirm final candidate provenance and inner-package checksums if not
  already recorded. The local source-build report and hosted CI results
  are distinct evidence.
- Complete applicable integrated qualification in [ROADMAP.md](../ROADMAP.md),
  including focused native responsiveness, HiDPI where available and
  documented remaining hardware and original-media coverage limitations.
  Obtain explicit maintainer approval before stable release; rc.2 is
  the engineering baseline, not a formally accepted release.
- M-04: a source whose full insertable interval fails validation may
  contain safe subintervals that cannot yet be selected through the
  media-bin workflow. Keep rejection fail-closed. Resolution through
  source In/Out selection remains scheduled for 1.1.0.
- L-02 (per-sample presentation-duration verification) and L-03
  (deterministic export preflight) remain scheduled for 0.8.0. The full
  export dialog overhaul remains scheduled for 0.12.0. Any demonstrated
  lossless correctness defect is a stable-release blocker.

The prior candidate's qualification and historical limitations are in
[RELEASE_NOTES_0.7.0-rc.1.md](RELEASE_NOTES_0.7.0-rc.1.md).
Do not merge, create release tags or publish without explicit maintainer
approval.
