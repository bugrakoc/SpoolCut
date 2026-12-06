# SpoolCut 0.7.0-rc.2

Status on 2026-12-06: corrective implementation committed, hosted Linux
and Windows CI passed, independent source review and targeted native
qualification pending. Not published. The published stable version
remains 0.6.1. The maintainer tested and accepted rc.1 on 2026-12-06;
rc.2 acceptance is separate.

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
These are implementation and test results, not independent closure of
the audit findings. The shutdown test exercises the worker/supervisor
using a deliberately stalled test subprocess and OS file-lock release;
it is not a native application-close test with actual FFmpeg. The
quantized-CFR regression is a unit fixture, not a new packaged MKV
thumbnail qualification. The selected-interval regression exercises
short audio coverage; broader decode-clock and history/recovery paths
still warrant focused review.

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

## Remaining gates and known limitations

- Independently review the rc.1-to-rc.2 corrective diff and establish
  closure of M-01, M-02, M-03, M-05 and L-01.
- Qualify affected native workflows on Linux and Windows: fractional
  CFR/VFR thumbnail accuracy, rapid edit/zoom changes, worker shutdown
  during real decoding, source replacement and explicit relink, rejection
  of unsafe intervals, project recovery and lossless export.
- Obtain the development-laptop qualification report if available.
  Its completion and local results have not yet been established; the
  hosted CI evidence above is independently inspected.
- Obtain rc.2 maintainer acceptance and complete remaining applicable
  integrated qualification in [ROADMAP.md](../ROADMAP.md), including
  outstanding hardware, HiDPI, performance and original-media coverage.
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
