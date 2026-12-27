# SpoolCut development instructions

## Active roadmap and implementation

- The root [ROADMAP.md](ROADMAP.md) is the single authoritative development
  roadmap. Work on `dev/0.13` for the 0.13 series. After 0.13.6
  acceptance, integrate into `dev/1.0` for renewed qualification.
  Keep `main` as the default integration branch outside this series.
- Use the root Cargo project and [build guide](docs/BUILD.md).
  The tagged Qt 0.6.0 CLI remains a regression reference.
- Retain Rust + egui, libmpv, FFmpeg and FFprobe. Do not replace the
  multimedia backend. Expand media acceptance/retiming rules only within
  the approved milestone scope and with appropriate validation.
- Preserve strict lossless export: no video re-encoding, duplicated or
  dropped selected pictures, or silent timing changes. Preserve the
  documented audio copy and rendering options, exact source cuts and
  rational timeline rates. Reject unsupported combinations safely.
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
