# SPDX-License-Identifier: GPL-3.0-only
"""Report required glibc symbols and external ELF dependencies in an AppImage."""

from pathlib import Path
import re
import subprocess
import sys


def readelf(path, *args):
    return subprocess.check_output(("readelf", *args, path), text=True)


def version_key(version):
    return tuple(map(int, version.split(".")))


def main(image, app):
    binaries = set()
    for file in [image, *sorted(app.rglob("*"))]:
        if file.is_file():
            with file.open("rb") as stream:
                if stream.read(4) == b"\x7fELF":
                    binaries.add(file)
    if image not in binaries or app / "bin/spoolcut" not in binaries:
        raise ValueError("expected an AppImage runtime and an extracted AppDir")

    # Static ELF requirements establish a lower bound on compatibility;
    # libraries opened at runtime and the host graphics stack need live tests.
    bundled = {file.name for file in binaries}
    all_versions = set()
    all_external = set()
    for file in sorted(binaries):
        sections = readelf(file, "--version-info", "--wide")
        # Inspect imported symbol versions, not versions the file defines.
        needs = sections.partition("Version needs section")[2]
        required = set(re.findall(r"\bName: GLIBC_(\d+(?:\.\d+)+)\b", needs))
        if "Name: GLIBC_PRIVATE" in needs:
            raise ValueError(f"{file.name} depends on GLIBC_PRIVATE")
        if "Name: GLIBC_ABI_DT_RELR" in needs:
            required.add("2.36")
        external = set(re.findall(r"\(NEEDED\).*Shared library: \[([^]]+)\]", readelf(file, "-dW"))) - bundled
        all_versions.update(required)
        all_external.update(external)
        name = image.name if file == image else file.relative_to(app)
        print(f"{name}\t{max(required, key=version_key, default='-')}\t{', '.join(sorted(external))}")

    print(f"Minimum glibc by symbol versions: {max(all_versions, key=version_key, default='none')}")
    print(f"External ELF dependencies: {', '.join(sorted(all_external))}")
    print("Graphics drivers, display servers and dynamically loaded modules also require a runtime test.")


if __name__ == "__main__":
    main(*(Path(arg) for arg in sys.argv[1:]))
