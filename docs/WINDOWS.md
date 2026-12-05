# Windows 11 x86-64

## Portable package

Extract the complete ZIP and run `SpoolCut/bin/SpoolCut.exe`.
The package includes libmpv, FFmpeg, FFprobe and `spoolcut-cli.exe`.
No MSYS2 installation is needed to run it. The editor automatically
falls back to the bundled Mesa OpenGL runtime if system OpenGL is unsupported.

To select software GUI and video explicitly in PowerShell:

```powershell
$env:SPOOLCUT_EGUI_GUI = 'software'
$env:SPOOLCUT_EGUI_VIDEO = 'software'
& .\SpoolCut\bin\SpoolCut.exe
Remove-Item Env:SPOOLCUT_EGUI_GUI
Remove-Item Env:SPOOLCUT_EGUI_VIDEO
```

See [renderer settings](BUILD.md#rendering-and-diagnostics) and the
[compatibility matrix](COMPATIBILITY.md) for tested environments and limits.
Unicode and spaces in project paths are supported; export stages beside the
destination and publishes without overwriting existing output.

## Native build

Use the MSVC Rust target and Visual Studio C++ build tools. Install
MSYS2 UCRT64 native runtime dependencies from the
[Windows CI job](../.github/workflows/rust.yml). From the repository root,
make the UCRT64 bin directory available on PATH in PowerShell (adjust
the path to your MSYS2 installation):

```powershell
$env:PATH = "C:\msys64\ucrt64\bin;$env:PATH"
cargo fmt --all --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo build --release --locked
& .\target\release\spoolcut-desktop.exe
```

The pinned toolchain is defined in `rust-toolchain.toml`. See
[packaging](PACKAGING.md) for producing the portable ZIP and matching
source archive. The old Qt build instructions are preserved at
[v0.6.0](https://github.com/bugrakoc/SpoolCut/blob/v0.6.0/docs/WINDOWS.md).
