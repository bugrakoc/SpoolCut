#!/usr/bin/env python3
"""Bundle SpoolCut and its exact corresponding Rust and native sources."""
from concurrent.futures import ThreadPoolExecutor
import argparse
import hashlib
import importlib.util
import io
import os
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
import tempfile
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[1]
VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]
NAME = f"SpoolCut-{VERSION}"


def reference(path):
    spec = importlib.util.spec_from_file_location("production_packaging", ROOT / path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def run(*args, **kwargs):
    return subprocess.run(args, check=True, **kwargs)


def output(*args, **kwargs):
    return subprocess.check_output(args, text=True, **kwargs).strip()


def checksums(*paths):
    for path in paths:
        with path.open("rb") as data:
            digest = hashlib.file_digest(data, "sha256").hexdigest()
        path.with_name(path.name + ".sha256").write_text(f"{digest}  {path.name}\n", encoding="utf-8")


def tree_files(root):
    """Yield files and stable relative paths on Linux and MSYS2."""
    base = root.as_posix().replace(chr(92), "/")
    for directory, children, filenames in os.walk(base):
        children.sort()
        relative = os.path.relpath(directory.replace(chr(92), "/"), base).replace(chr(92), "/")
        for name in sorted(filenames):
            path = Path(relative) / name
            yield root / path, path


# Vendor the locked dependency graph and record notices for the target's
# normal/build dependency closure. Verify offline metadata resolution.
def rust_sources(bundle, sources, target):
    cargo = shutil.which("cargo") or str(Path.home() / ".cargo/bin/cargo.exe")
    vendor = sources / "vendor"
    with (sources / "vendor.log").open("w", encoding="utf-8") as log:
        configuration = output(cargo, "vendor", "--locked", "--versioned-dirs", vendor, cwd=ROOT, stderr=log)
    config = sources / "SpoolCut/.cargo"
    config.mkdir(parents=True, exist_ok=True)
    # Relocate Cargo's source replacement to the sibling vendor directory.
    configuration = re.sub(r'^directory = .*$', 'directory = "../vendor"', configuration, flags=re.M)
    (config / "config.toml").write_text(configuration + "\n", encoding="utf-8")
    inventory = ["Crate\tVersion\tLicense"]
    notices = bundle / "licenses/rust"
    notices.mkdir(parents=True)
    tree = output(cargo, "tree", "--locked", "--target", target, "--edges", "normal,build",
                  "--prefix", "none", "--format", "{p}", cwd=ROOT)
    active = {line.removesuffix(" (*)").split(" (")[0].replace(" v", "-", 1) for line in tree.splitlines()}
    for directory in sorted(vendor.iterdir()):
        if directory.name not in active:
            continue
        package = tomllib.loads((directory / "Cargo.toml").read_text(encoding="utf-8"))["package"]
        license = package.get("license")
        if not license or ("LicenseRef" in license and "GPL-3.0-only" not in license):
            raise RuntimeError(f"Crate license requires resolution: {directory.name}: {license}")
        inventory.append(f"{package['name']}\t{package['version']}\t{license}")
        markers = ("LICENSE", "COPYING", "NOTICE", "OFL", "UNLICENSE", "COPYRIGHT")
        for file, relative in tree_files(directory):
            if file.is_file() and any(part.upper().startswith(markers) for part in relative.parts):
                destination = notices / directory.name / relative
                destination.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(file, destination)
    (bundle / "Rust-crates.tsv").write_text("\n".join(inventory) + "\n", encoding="utf-8")
    shutil.copy2(bundle / "Rust-crates.tsv", sources)
    run(cargo, "metadata", "--locked", "--offline", "--format-version", "1",
        cwd=config.parent, stdout=subprocess.DEVNULL)
    (sources / "BUILD.txt").write_text(
        "From SpoolCut, run cargo build --release --locked --offline with "
        "the pinned rust-toolchain.toml. See README.md there for native packaging and tests. "
        "The Cargo configuration uses the adjacent vendor directory.\n", encoding="utf-8")


# Archive the selected Git revision, not an arbitrary working tree snapshot.
# Both delivered archives carry that source revision for provenance checks.
def common(bundle, sources, revision, target):
    bundle.mkdir(parents=True, exist_ok=True)
    tracked = sources / "SpoolCut"
    tracked.mkdir(parents=True)
    archive = subprocess.check_output(["git", "archive", "--format=tar", revision], cwd=ROOT)
    with tarfile.open(fileobj=io.BytesIO(archive)) as content:
        content.extractall(tracked, filter="data")
    for folder in (bundle, sources):
        (folder / "source-revision.txt").write_text(revision + "\n", encoding="utf-8")
    shutil.copy2(ROOT / "LICENSE", bundle)
    guide = (tracked / "docs/BUILD.md").read_text(encoding="utf-8")
    (bundle / "Read me.md").write_text(
        f"# SpoolCut {VERSION}\n" + guide.split("\n", 1)[1], encoding="utf-8")
    rust_sources(bundle, sources, target)


# Reject nonfree builds and record the actual bundled configuration.
def ffmpeg_configuration(ffmpeg, *destinations):
    build = output(ffmpeg, "-hide_banner", "-buildconf")
    if "--enable-nonfree" in build:
        raise RuntimeError("Distribution blocked by nonfree FFmpeg configuration")
    for directory in destinations:
        (directory / "FFmpeg-buildconf.txt").write_text(build + "\n", encoding="utf-8")


# Record static ABI evidence from the runtime and the entire AppDir.
def audit_elf(image, app):
    revision = reference("packaging/linux/audit-elf.py")
    binaries = []
    for file in [image, *sorted(app.rglob("*"))]:
        if file.is_file():
            with file.open("rb") as stream:
                if stream.read(4) == b"\x7fELF":
                    binaries.append(file)
    bundled = {file.name for file in binaries}
    versions, external = set(), set()
    records = []
    for file in binaries:
        needs = revision.readelf(file, "--version-info", "--wide").partition("Version needs section")[2]
        required = set(re.findall(r"\bName: GLIBC_(\d+(?:\.\d+)+)\b", needs))
        if "Name: GLIBC_PRIVATE" in needs:
            raise ValueError(f"{file.name} depends on GLIBC_PRIVATE")
        if "Name: GLIBC_ABI_DT_RELR" in needs:
            required.add("2.36")
        unbundled = set(re.findall(r"\(NEEDED\).*Shared library: \[([^]]+)\]",
                                  revision.readelf(file, "-dW"))) - bundled
        name = image.name if file == image else file.relative_to(app)
        records.append(f"{name}\t{max(required, key=revision.version_key, default='-')}\t{', '.join(sorted(unbundled))}")
        versions.update(required)
        external.update(unbundled)
    records.append(f"Minimum glibc by symbol versions: {max(versions, key=revision.version_key, default='none')}")
    records.append(f"External ELF dependencies: {', '.join(sorted(external))}")
    return "\n".join(records) + "\n"


def linux(executable, dist, scratch, revision):
    native = reference("packaging/linux/native.py")
    app = scratch / f"{NAME}.AppDir"
    sources = scratch / f"{NAME}-Linux-sources"
    common(app, sources, revision, "x86_64-unknown-linux-gnu")
    runtime = scratch / "runtime-x86_64"
    native.fetch(native.RUNTIME[0], runtime)
    if native.digest(runtime) != native.RUNTIME[1]:
        raise RuntimeError("AppImage runtime digest changed")
    runtime.chmod(0o755)
    runtime_sources = sources / "AppImage-runtime"
    runtime_sources.mkdir()
    native.fetch(f"https://codeload.github.com/AppImage/type2-runtime/tar.gz/{native.RUNTIME_REV}",
                 runtime_sources / "type2-runtime.tar.gz")
    # Use the license from the exact source revision already bundled.
    with tarfile.open(runtime_sources / "type2-runtime.tar.gz") as archive:
        with archive.extractfile(f"type2-runtime-{native.RUNTIME_REV}/LICENSE") as license_file:
            (app / "AppImage-runtime-LICENSE").write_bytes(license_file.read())
    run("bash", ROOT / "packaging/linux/runtime-sources.sh", runtime_sources, app / "runtime-licenses")

    mpv = Path(output("pkg-config", "--variable=libdir", "mpv")) / "libmpv.so.2"
    ffmpeg, ffprobe = Path("/usr/bin/ffmpeg"), Path("/usr/bin/ffprobe")
    # Winit loads the X11 keyboard companion dynamically. Bundle it with
    # the core library already pulled in by libmpv's dependency closure.
    # The companion accesses keymap internals of the corresponding core.
    xkb_x11 = native.LIB / "libxkbcommon-x11.so.0"
    runtime_libraries = (mpv, xkb_x11)
    # Collect native dependencies without bundling the host ABI/driver stack.
    files = {*(lib.resolve() for lib in runtime_libraries), ffmpeg, ffprobe}
    for source in (executable, executable.with_name("spoolcut"), executable.with_name("spoolcut-export"), ffmpeg, ffprobe, *runtime_libraries):
        native.copy(source, app / ("lib" if source in runtime_libraries else "bin") / source.name)
        dependencies = output("ldd", source)
        if "not found" in dependencies:
            raise RuntimeError(f"Unresolved dependencies for {source}\n{dependencies}")
        for name, path in re.findall(r"^\s*(\S+) => (/\S+)", dependencies, re.M):
            if not native.HOST.match(name):
                if re.match(r"libQt", name):
                    raise RuntimeError(f"Unexpected Qt runtime dependency: {name}")
                library = Path(path)
                files.add(library.resolve())
                native.copy(library, app / "lib" / name)
    rust_notices = app / "licenses/rust"
    rust_notices.rename(scratch / "rust-notices")
    (app / "licenses").rmdir()
    native.collect_sources(files, app, sources)
    (scratch / "rust-notices").rename(rust_notices)
    (sources / "SpoolCut-source.tar").unlink()
    ffmpeg_configuration(ffmpeg, app, sources)

    app_id = "io.github.bugrakoc.SpoolCut"
    (app / f"{app_id}.desktop").write_text(
        "[Desktop Entry]\nType=Application\nName=SpoolCut\n"
        f"Icon={app_id}\nExec=AppRun\nCategories=AudioVideo;Video;\n", encoding="utf-8")
    shutil.copy2(ROOT / "assets/io.github.bugrakoc.SpoolCut.png", app / f"{app_id}.png")
    (app / ".DirIcon").symlink_to(f"{app_id}.png")
    apprun = app / "AppRun"
    apprun.write_text('''#!/bin/sh
set -eu
base=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
export LD_LIBRARY_PATH="$base/lib"
if [ "${1-}" = --cli ]; then
    shift
    exec "$base/bin/spoolcut" "$@"
fi
exec "$base/bin/spoolcut-desktop" "$@"
''', encoding="utf-8")
    apprun.chmod(0o755)
    fs = scratch / "app.squashfs"
    run("mksquashfs", app, fs, "-comp", "zstd", "-noappend", "-processors", "2", "-root-owned")
    image = dist / f"{NAME}-Linux-x86_64.AppImage"
    with image.open("wb") as target:
        for part in (runtime, fs):
            with part.open("rb") as data:
                shutil.copyfileobj(data, target)
    image.chmod(0o755)
    (dist / f"{NAME}-Linux-ABI.txt").write_text(audit_elf(image, app), encoding="utf-8")
    source = dist / (sources.name + ".tar.zst")
    run("tar", "--zstd", "-cf", source, "-C", scratch, sources.name)
    checksums(image, source)
    return image


def windows(executable, dist, scratch, revision, prefix):
    native = reference("packaging/windows/native.py")
    bundle = scratch / "SpoolCut"
    sources = scratch / f"{NAME}-Windows-sources"
    common(bundle, sources, revision, "x86_64-pc-windows-msvc")
    bin_dir = bundle / "bin"
    native_sources = sources / "MSYS2"
    native_sources.mkdir()
    dll = next((prefix / "bin" / name for name in ("libmpv-2.dll", "mpv-2.dll")
                if (prefix / "bin" / name).is_file()), None)
    if dll is None:
        raise RuntimeError("MSYS2 libmpv API 2 DLL is missing")
    files = native.installed_files()
    roots = [
        (executable, bin_dir / "SpoolCut.exe"),
        (executable.with_name("spoolcut.exe"), bin_dir / "spoolcut-cli.exe"),
        (executable.with_name("spoolcut-export.exe"), bin_dir / "spoolcut-export.exe"),
        (dll, bin_dir / dll.name),
    ]
    roots.extend((prefix / "bin" / name, bin_dir / name) for name in ("ffmpeg.exe", "ffprobe.exe"))
    # Glutin's WGL core entry points are static imports. The alternate
    # executable starts in its own directory with Mesa's app-local DLLs.
    # Resolve system OpenGL at the import boundary so its alternative Mesa
    # implementation and transitive dependencies do not enter bin at all.
    packages = native.copy_pe_runtime(prefix, bin_dir, roots, files, system_dlls={"opengl32.dll"})
    software = bundle / "software"
    mesa = ("opengl32.dll", "libgallium_wgl.dll")
    software_roots = [(executable, software / "SpoolCut.exe"), (executable.with_name("spoolcut-export.exe"), software / "spoolcut-export.exe")]
    software_roots.extend((prefix / "bin" / name, software / name) for name in mesa)
    packages.update(native.copy_pe_runtime(prefix, software, software_roots, files))
    if any((bin_dir / name).exists() for name in (*mesa, "libLLVM-23.dll")):
        raise RuntimeError("Software-only Mesa runtime entered the system OpenGL closure")
    msys = prefix.parent
    # Source archives must correspond to the installed package versions,
    # not merely the current package names in a rolling repository.
    database = native.package_database(msys)
    versions = dict(line.split(maxsplit=1) for line in native.run("pacman", "-Q", capture=True).decode().splitlines())
    packages.update(native.UCRT + name for name in ("crt", "headers", "gcc"))
    filenames = set()
    inventory = ["Package\tVersion\tLicenses\tBinary SHA-256\tCorresponding source"]
    for name in sorted(packages):
        record = database[name]
        version = versions[name]
        if version != record["VERSION"]:
            raise RuntimeError(f"Installed and repository versions of {name} differ")
        filename = f"{record['BASE']}-{version.replace(':', '~')}.src.tar.zst"
        filenames.add(filename)
        licenses = ", ".join(record.get("LICENSE", "").splitlines())
        inventory.append(f"{name}\t{version}\t{licenses}\t{record['SHA256SUM']}\t{native.source_url(filename)}")
        for path in files[name]:
            if path.startswith("share/licenses/"):
                native.copy_file(prefix, path, bundle)
    for directory in (bundle, sources):
        (directory / "MSYS2-packages.tsv").write_text("\n".join(inventory) + "\n", encoding="utf-8")
    with ThreadPoolExecutor(max_workers=4) as pool:
        list(pool.map(lambda name: native.download_source(name, native_sources), sorted(filenames)))
    native.verify_sources(msys, native_sources, sorted(filenames))
    ffmpeg_configuration(bin_dir / "ffmpeg.exe", bundle, sources)
    package = dist / f"{NAME}-Windows-x86_64.zip"
    # Several reproducible upstream notice files have epoch mtimes.
    # Preserve the file bytes and clamp only ZIP's DOS date field.
    with zipfile.ZipFile(package, "w", zipfile.ZIP_DEFLATED, strict_timestamps=False) as archive:
        for path, relative in tree_files(bundle):
            if path.is_file():
                archive.write(path, (Path(bundle.name) / relative).as_posix())
    source = dist / (sources.name + ".tar.zst")
    run(msys / "usr/bin/tar.exe", "--force-local", "--zstd", "-cf", source.as_posix(), "-C", scratch.as_posix(), sources.name)
    checksums(package, source)
    return package


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--msys2-prefix", type=Path)
    args = parser.parse_args()
    os.chdir(ROOT)
    if output("git", "status", "--porcelain", "--untracked-files=no"):
        parser.error("Commit candidate changes before packaging")
    revision = output("git", "rev-parse", "HEAD")
    dist = args.output.resolve()
    dist.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="spoolcut-egui-package-", dir=dist) as temporary:
        scratch = Path(temporary)
        if args.msys2_prefix:
            print(windows(args.executable.resolve(), dist, scratch, revision, args.msys2_prefix.resolve()))
        else:
            print(linux(args.executable.resolve(), dist, scratch, revision))


if __name__ == "__main__":
    main()
