"""Shared MSYS2 UCRT64 runtime dependency and corresponding-source collection helpers."""

from collections import deque
import hashlib
import io
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
import urllib.parse
import urllib.request

MSYS2 = "https://repo.msys2.org/mingw"
UCRT = "mingw-w64-ucrt-x86_64-"


def run(*args, capture=False, cwd=None):
    try:
        return subprocess.run(args, check=True, capture_output=capture, cwd=cwd).stdout
    except subprocess.CalledProcessError as error:
        if error.stderr:
            sys.stderr.buffer.write(error.stderr)
            sys.stderr.flush()
        raise


# Read repository metadata without installing or updating any packages.
def package_database(msys):
    db_path = msys / "var/lib/pacman/sync/ucrt64.db"
    data = run(str(msys / "usr/bin/zstd.exe"), "-dc", db_path.as_posix(), capture=True)
    packages = {}
    with tarfile.open(fileobj=io.BytesIO(data)) as database:
        for member in database:
            if not member.name.endswith("/desc"):
                continue
            content = database.extractfile(member).read().decode("utf-8")
            fields = {
                name.strip("%"): value
                for name, value in (block.split("\n", 1) for block in content.strip().split("\n\n"))
            }
            packages[fields["NAME"]] = fields
    return packages


# Traverse the PE import closure. System DLLs remain host-provided and
# MSYS-linked executables are rejected from the native portable package.
def copy_pe_runtime(prefix, bin_dir, roots, files, *, system_dlls=()):
    packages = set()
    # Track package owners for the corresponding-source inventory as files
    # enter the runtime closure, including transitive dependencies.
    owners = {path: package for package, paths in files.items() for path in paths}
    known_dlls = {p.name.lower(): p for p in (prefix / "bin").glob("*.dll")
                  if p.name.lower() not in system_dlls}
    pending = deque(roots)
    copied = set()
    while pending:
        source, target = pending.popleft()
        if target in copied:
            continue
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, target)
        copied.add(target)
        if source.is_relative_to(prefix):
            packages.add(owners[source.relative_to(prefix).as_posix()])
        imports = run("objdump", "-p", str(source), capture=True).decode(errors="replace")
        for name in re.findall(r"DLL Name:\s+(\S+)", imports, re.IGNORECASE):
            lower = name.lower()
            if lower == "msys-2.0.dll":
                raise RuntimeError(f"{source.name} depends on the MSYS runtime")
            if lower in known_dlls:
                dependency = known_dlls[lower]
                pending.append((dependency, bin_dir / dependency.name))
            elif not (
                lower.startswith(("api-ms-win-", "ext-ms-win-"))
                or (Path(os.environ["SystemRoot"]) / "System32" / lower).is_file()
            ):
                raise RuntimeError(f"Missing DLL {name} imported by {source.name}")
    return packages


def installed_files():
    files = {}
    listing = run("pacman", "-Ql", capture=True).decode()
    for line in listing.splitlines():
        package, path = line.split(maxsplit=1)
        if path.startswith("/ucrt64/") and not path.endswith("/"):
            files.setdefault(package, []).append(path.removeprefix("/ucrt64/"))
    return files


def copy_file(prefix, path, destination):
    source = prefix / path
    if source.is_file():
        target = destination / path
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, target)


def source_url(name):
    return f"{MSYS2}/sources/{urllib.parse.quote(name)}"


def download_source(name, directory):
    # Fetch the exact archive and detached signature as a pair; verification
    # is performed separately against the installed public keyring.
    for suffix in ("", ".sig"):
        url = source_url(name + suffix)
        for attempt in range(3):
            try:
                with urllib.request.urlopen(url, timeout=60) as response:
                    with (directory / (name + suffix)).open("wb") as output:
                        shutil.copyfileobj(response, output)
                break
            except OSError as error:
                if attempt == 2 or getattr(error, "code", None) == 404:
                    raise RuntimeError(f"Cannot fetch corresponding source: {url}") from error
                time.sleep(2 ** attempt)


def verify_sources(msys, directory, filenames):
    # Verify against the MSYS2 keyring installed by pacman without changing
    # its trust database or relying on access to its private key directory.
    keyring = msys / "usr/share/pacman/keyrings"
    revoked = set((keyring / "msys2-revoked").read_text().split())
    msys_bin = msys / "usr/bin"
    cygpath = str(msys_bin / "cygpath.exe")
    def posix_path(path):
        return run(cygpath, "-u", str(path), capture=True).decode().strip()

    verifier = str(msys_bin / "gpgv.exe")
    source_dir = posix_path(directory)
    with tempfile.TemporaryDirectory(prefix="spoolcut-gpg-") as home:
        home = posix_path(home)
        public_keys = f"{home}/msys2.gpg"
        run(str(msys_bin / "gpg.exe"), "--batch", "--homedir", home, "--dearmor",
            "--output", public_keys, posix_path(keyring / "msys2.gpg"))
        for name in filenames:
            archive = f"{source_dir}/{name}"
            status = run(verifier, "--homedir", home, "--keyring", public_keys,
                         "--status-fd", "1", archive + ".sig", archive, capture=True).decode()
            valid = [line.split() for line in status.splitlines()
                     if line.startswith("[GNUPG:] VALIDSIG ")]
            if not valid or any(fields[2] in revoked or fields[-1] in revoked for fields in valid):
                raise RuntimeError(f"Invalid or revoked MSYS2 signature: {name}")

