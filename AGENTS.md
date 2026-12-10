# SpoolCut development instructions

## Active roadmap and implementation

- The root [ROADMAP.md](ROADMAP.md) is the single authoritative development
  roadmap. SpoolCut 0.6.1 remains the published stable release. The
  maintainer accepted the 0.7.0-rc.1 packages on 2026-12-06. The approved
  five audit fixes and version 0.7.0-rc.2 are implemented at
  `fdb3743b9e85954a726263847e19ad2cd9438941`; Linux and Windows CI passed.
  The local [rc.2 qualification report](docs/0.7.0-rc.2-QUALIFICATION.md)
  records successful Linux tests, and the maintainer reports passing
  manual Windows testing on 2026-12-06. The
  [independent rc.2 audit](docs/0.7.0-rc.2-INDEPENDENT-AUDIT.md) is complete:
  M-01 and L-01 are resolved; M-02, M-03 and M-05 are partially resolved.
  The next task is the narrowly scoped 0.7.0-rc.3 corrective pass defined
  in ROADMAP.md, on `feature/0.7.0-magnetic-timeline` (PR #12).
  Documentation preparation does not authorize implementation: start
  code changes only on explicit maintainer instruction. Retain rc.2
  version metadata until that instruction. Fix RC2-M01, RC2-M02 and
  RC2-M03; include RC2-L01 and the conditional RC2-M04 scope defined in
  ROADMAP.md. Preserve existing qualification evidence and approved
  deferrals; do not repeat passing manual checks unless affected.
  Run the normal full automated Linux and Windows qualification for rc.3,
  record targeted regression results and remaining limitations, and
  require independent review and maintainer approval before stable release.
- `main` is the canonical Rust development branch. Base feature and fix
  branches on `main` and target it for integration; use
  the root Cargo project (`src/`, `tests/`, `scripts/`) as the active
  implementation. See [docs/BUILD.md](docs/BUILD.md) for build and test commands. The released C++/Qt 0.6.0 implementation is the
  behavioral and project-format reference, preserved on `cpp-qt` and
  `v0.6.0`, not the future development stack.
- Retain Rust + egui, libmpv, FFmpeg and FFprobe. Do not replace the
  multimedia backend. Expand media acceptance/retiming rules only within
  the approved milestone scope and with appropriate validation.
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

## Source code documentation

- Document substantive Rust modules using module-level documentation comments (`//!`).
- Document public APIs and significant internal functions, types and invariants using Rust documentation comments (`///`).
- Explain non-obvious algorithms, timestamp calculations, codec constraints, ownership rules, platform workarounds and architectural decisions.
- Document the safety assumptions of unsafe Rust operations using appropriate safety documentation and `// SAFETY:` comments.
- Explain the purpose of non-obvious regression tests and unusual test fixtures.
- Prefer explaining rationale, constraints and guarantees over restating executable code.
- Avoid redundant comments for trivial or self-explanatory operations.
- Update affected comments and documentation whenever implementation behavior changes.
- Write all source code documentation in English.
- Do not invent implementation rationale or claim guarantees that have not been established by the code and its validation.
- Preserve the strict lossless editing and export invariants when documenting or modifying the implementation.

## Long-running operations and token efficiency

This development machine uses older hardware. Compilation, dependency installation, automated testing and packaging may take considerably longer than on modern systems.

- Avoid frequent polling of background terminal sessions.
- Use longer blocking waits where supported, preferably 60–120 seconds for compilation and testing.
- Do not perform unnecessary reasoning between checks of an ongoing process.
- Redirect verbose build and test output to log files and inspect relevant sections when necessary.
- Do not interpret slow execution as a failure without supporting evidence.
- Reuse incremental build artifacts whenever appropriate.
- Continue independent useful work while long-running operations execute, where safe.
- Do not compromise testing completeness or correctness to reduce token consumption.
