"""Shared Debian runtime dependency and corresponding-source collection helpers."""

import hashlib
from pathlib import Path
import re
import shutil
import subprocess

RUNTIME = ("https://github.com/AppImage/type2-runtime/releases/download/continuous/runtime-x86_64",
           "617aa77314d57c8b8e4fae9c3f0b35af7b30d5529cb69e98f64f92510ed98a46")
RUNTIME_REV = "fedfad51acc2860b2916a1eef32ba4a500ff31ef"
# Leave the kernel-facing graphics stack and the base system ABI to the host.
HOST = re.compile(r"^(?:ld-linux[^/]*|lib(?:c|m|dl|rt|pthread|resolv|util|nss_\w+|"
                  r"GL[^.]*|EGL[^.]*|OpenGL|gbm|drm[^.]*|vulkan|wayland-[^.]+))\.so")
LIB = Path("/usr/lib/x86_64-linux-gnu")


def output(*args):
    return subprocess.check_output(args, text=True).strip()


def fetch(url, target):
    # Use the same bounded retries as runtime-sources.sh for transient 5xx errors.
    run("curl", "-fsSL", "--retry", "3", "--max-time", "90", url, "-o", target)


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def run(*args, **kwargs):
    subprocess.run(args, check=True, **kwargs)


def copy(source, target):
    target.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(source, target)


def collect_sources(files, app, sources):
    # Debian records installed package ownership and source versions. Keep the
    # exact signed-package source version rather than tracking a moving URL.
    binaries = set()
    for path in files:
        candidates = [path, Path(str(path).removeprefix("/usr"))] if str(path).startswith("/usr/lib/") else [path]
        for candidate in candidates:
            result = subprocess.run(["dpkg-query", "-S", str(candidate)], text=True, capture_output=True)
            if result.returncode == 0:
                binaries.add(result.stdout.split(": ", 1)[0])
                break
        else:
            raise RuntimeError(f"Could not identify Debian package for {path}")
    # Preserve binary-to-source provenance for exactly the copied packages.
    records = output("dpkg-query", "-W",
                     "-f=${binary:Package}\t${Version}\t${source:Package}\t${source:Version}\n",
                     *sorted(binaries)).splitlines()
    manifest = "Binary package\tBinary version\tSource package\tSource version\n" + "\n".join(records) + "\n"
    for directory in (app, sources):
        (directory / "Debian-packages.tsv").write_text(manifest, encoding="utf-8")
    notice_dir = app / "licenses"
    notice_dir.mkdir()
    wanted = set()
    for line in records:
        binary, _, source, version = line.split("\t")
        name = binary.split(":")[0]
        copy(Path("/usr/share/doc") / name / "copyright", notice_dir / (name + ".copyright"))
        wanted.add(f"{source}={version}")

    native = sources / "Debian"
    native.mkdir()
    run("apt-get", "source", "--download-only", "--only-source", *sorted(wanted), cwd=native)
    run("git", "archive", "--format=tar", "-o", sources / "SpoolCut-source.tar", "HEAD")

