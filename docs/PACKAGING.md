# Packaging SpoolCut

The active Rust project is built from the repository root using the pinned
toolchain. Cargo.toml supplies the version. The [Rust workflow](../.github/workflows/rust.yml)
is the authoritative cross-platform package and verification recipe.

## Linux x86-64

Use Debian 13 with the dependencies and Debian source repositories configured
as in the workflow. From a clean, committed checkout:

```sh
cargo build --release --locked
python3 scripts/package.py target/release/spoolcut-desktop dist
(cd dist && sha256sum -c *.sha256)
```

The AppImage includes libmpv, FFmpeg, FFprobe, required native dependencies,
Rust notices and source provenance. Graphics drivers and the base system ABI
remain host-provided. Use `--appimage-extract-and-run` when FUSE is unavailable.

## Windows x86-64

Build with the pinned Rust MSVC toolchain, then package from MSYS2 UCRT64
using the dependencies in the workflow.

```sh
python scripts/package.py target/release/spoolcut-desktop.exe dist \
  --msys2-prefix "$(cygpath -m "$MINGW_PREFIX")"
(cd dist && sha256sum -c *.sha256)
```

See [Windows build instructions](WINDOWS.md) for the toolchain setup.
The ZIP includes an app-local Mesa software OpenGL fallback, the GUI,
CLI, media tools, native dependencies and corresponding notices.

## Corresponding sources and qualification

The packager archives the exact committed revision, vendors locked Cargo
dependencies, records native package inventories and collects matching
native sources and notices. The source archive's `SpoolCut/` directory
contains the root Cargo project, with a Cargo configuration pointing to
the adjacent `vendor/` directory. The packager verifies offline Cargo
metadata resolution. The generated BUILD.txt explains offline compilation.
Keep the corresponding source archives available when redistributing binaries.

The Linux and Windows CI jobs verify the relocated packages, renderer startup,
stream-copy regressions, and differential CLI parity against the checksum-pinned
Qt 0.6.0 release. See [compatibility](COMPATIBILITY.md) and
[package validation](RUST_EGUI_PACKAGE_VALIDATION.md) for the tested scope.
No release is published automatically; maintainer approval is required.

The historical Qt packaging guide is preserved at
[v0.6.0](https://github.com/bugrakoc/SpoolCut/blob/v0.6.0/docs/PACKAGING.md).
