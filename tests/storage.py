#!/usr/bin/env python3
"""Linux worker space gate with simulated availability, without filling a disk."""
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile


def check(app, root):
    # Limit only the worker's staging directory. The parent and source
    # inspection still see real free space, so an early check cannot pass
    # this test on behalf of the execution-time check.
    shim = root / "space.so"
    subprocess.run(["cc", "-shared", "-fPIC", "-x", "c", "-", "-ldl", "-o", shim],
                   check=True, text=True, input=r"""
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdlib.h>
#include <string.h>
#include <sys/statvfs.h>

int statvfs(const char *path, struct statvfs *info) {
    int (*real_query)(const char *, struct statvfs *) = dlsym(RTLD_NEXT, "statvfs");
    int result = real_query(path, info);
    if (!result && strstr(path, "/.spoolcut-")) {
        info->f_frsize = 1;
        info->f_bavail = strtoull(getenv("TEST_FREE"), NULL, 10);
    }
    return result;
}
""")
    source = Path(__file__).resolve().parent / "media/export-a.mp4"
    project = root / "repeat.json"
    project.write_text(json.dumps({
        "sources": {"a": str(source)},
        "clips": [dict(source="a", in_pts=0, out_pts=72000)] * 4,
    }))
    output = root / "repeat.mp4"

    def export(free):
        result = subprocess.run([app, "export", project, output, "--video-only"],
                                env=dict(os.environ, LD_PRELOAD=str(shim), TEST_FREE=str(free)),
                                capture_output=True, text=True, timeout=90)
        assert not list(root.glob(".spoolcut-*"))
        return result

    refused = export(0)
    match = re.search(r"Estimated peak (\d+) bytes, available 0 bytes", refused.stderr)
    assert refused.returncode == 1 and match and not output.exists(), refused
    peak = int(match[1])
    short = export(peak - 1)
    assert short.returncode == 1 and "Insufficient disk space" in short.stderr, short
    assert not output.exists()
    accepted = export(peak)
    assert accepted.returncode == 0, accepted
    size = output.stat().st_size
    assert size <= peak < 2 * size
    print(f"{app.name} accepted simulated {peak} bytes for {size} bytes of output "
          "and rejected one byte less")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        check(Path(sys.argv[1]).resolve(), Path(directory))
