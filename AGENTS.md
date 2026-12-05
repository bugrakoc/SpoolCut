# SpoolCut development instructions

## Active roadmap and implementation

- The root [ROADMAP.md](ROADMAP.md) is the single authoritative development
  roadmap. The current target is 0.6.1: Rust migration, desktop parity
  and stabilization. Do not start 0.7.0 features during this milestone.
- Work on `develop/rust-egui` for Rust development; use
  `prototypes/egui/` as the active implementation and its README for build
  and test commands. The released C++/Qt 0.6.0 implementation is the
  behavioral and project-format reference, not the future development stack.
- Retain Rust + egui, libmpv, FFmpeg and FFprobe. Do not replace the
  multimedia backend or expand media acceptance/retiming rules for 0.6.1.
- Preserve strict lossless export: no video re-encoding, duplicated or
  dropped selected pictures, or silent timing changes. Preserve the
  current audio stream-copy policy, exact source cuts and rational
  timeline rates; reject unsupported combinations safely.
- Historical prototype plans, progress logs, reports and evidence
  (including archived plans) do not constitute active development
  instructions. Their old architecture recommendations and agent rules
  are superseded by this file and ROADMAP.md.
- Run applicable tests, preserve regression evidence and distinguish
  passed, failed and unverified checks. Do not mark a hardware or native
  desktop check complete without actual evidence. Keep telemetry disabled.
- Keep dedicated optimization deferred unless required to resolve a
  demonstrated defect or qualification failure.
- Do not publish a release or create release tags without explicit
  maintainer approval. A finished release candidate is not a published
  release.

### Long-running operations and token efficiency

This development machine uses older hardware. Compilation, dependency installation, automated testing and packaging may take considerably longer than on modern systems.

- Avoid frequent polling of background terminal sessions.
- Use longer blocking waits where supported, preferably 60–120 seconds for compilation and testing.
- Do not perform unnecessary reasoning between checks of an ongoing process.
- Redirect verbose build and test output to log files and inspect relevant sections when necessary.
- Do not interpret slow execution as a failure without supporting evidence.
- Reuse incremental build artifacts whenever appropriate.
- Continue independent useful work while long-running operations execute, where safe.
- Do not compromise testing completeness or correctness to reduce token consumption.
