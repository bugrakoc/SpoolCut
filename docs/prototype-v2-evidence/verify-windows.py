#!/usr/bin/env python3
"""Check the downloaded Windows ZIP and inventory the two renderer closures."""
import argparse
import hashlib
import json
from pathlib import Path, PurePosixPath
import zipfile


def check(package, revision):
    with package.open("rb") as data:
        digest = hashlib.file_digest(data, "sha256").hexdigest()
    checksum = package.with_name(package.name + ".sha256")
    assert checksum.read_text(encoding="utf-8").split()[0] == digest
    with zipfile.ZipFile(package) as archive:
        assert archive.testzip() is None
        prefix = PurePosixPath(archive.infolist()[0].filename).parts[0]
        def read(name):
            return archive.read(f"{prefix}/{name}")
        candidate = read("source-revision.txt").decode().strip()
        assert candidate == revision
        inventory = read("MSYS2-packages.tsv").decode().splitlines()
        rust = read("Rust-crates.tsv").decode().splitlines()
        entries = {PurePosixPath(item.filename).relative_to(prefix).as_posix(): item
                   for item in archive.infolist() if not item.is_dir()}
        groups = {}
        for folder in ("bin", "software"):
            selected = [item for path, item in entries.items() if path.startswith(folder + "/")]
            groups[folder] = dict(
                bytes=sum(item.file_size for item in selected),
                zip_bytes=sum(item.compress_size for item in selected),
                files=len(selected),
            )
        executable = "SpoolCut-egui-Prototype.exe"
        assert read(f"bin/{executable}") == read(f"software/{executable}")
        assert any(path.lower() in ("bin/libmpv-2.dll", "bin/mpv-2.dll") for path in entries)
        assert {"bin/ffmpeg.exe", "bin/ffprobe.exe"} <= entries.keys()
        assert {"software/opengl32.dll", "software/libgallium_wgl.dll"} <= entries.keys()
        llvm = [path for path in entries if PurePosixPath(path).name.lower().startswith("libllvm-")]
        assert llvm and all(path.startswith("software/") for path in llvm)
        assert "bin/opengl32.dll" not in entries and "bin/libgallium_wgl.dll" not in entries
        return dict(
            source_revision=candidate, sha256=digest, bytes=package.stat().st_size,
            extracted_bytes=sum(item.file_size for item in entries.values()),
            directories=groups, msys2_packages=len(inventory) - 1, rust_crates=len(rust) - 1,
            large_files=[dict(path=path, bytes=item.file_size, zip_bytes=item.compress_size)
                         for path, item in sorted(entries.items(), key=lambda entry: -entry[1].file_size)
                         if item.file_size >= 5_000_000],
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("package", type=Path)
    parser.add_argument("revision")
    args = parser.parse_args()
    print(json.dumps(check(args.package, args.revision), indent=2))
