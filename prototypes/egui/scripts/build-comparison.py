#!/usr/bin/env python3
"""Run equal, two-job build exercises in disposable copies of the three revisions."""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import time

QT = "2ac7a1f6f5ed00416d2cc334ffa0a5cf7ec6fbe6"
SLINT = "757196c4f4fc5f36b8ac8af3cc886180dc25b220"
ROOT = Path(__file__).resolve().parents[3]


def snapshot(revision, root):
    root.mkdir()
    with subprocess.Popen(["git", "archive", revision], cwd=ROOT, stdout=subprocess.PIPE) as archive:
        subprocess.run(["tar", "-xf", "-", "-C", root], stdin=archive.stdout, check=True)
        if archive.wait() != 0:
            raise RuntimeError(f"Could not archive {revision}")


def timed(name, directory, command, output, timeout=1800):
    env = dict(os.environ, CARGO_BUILD_JOBS="2", CMAKE_BUILD_PARALLEL_LEVEL="2")
    env.pop("CARGO_TARGET_DIR", None)
    log = output / f"{name}.log"
    timing = output / f"{name}.time"
    with log.open("w") as file:
        result = subprocess.run(
            ["/usr/bin/time", "-o", timing, "-f", "%e %M", *command], cwd=directory,
            stdout=file, stderr=subprocess.STDOUT, env=env, timeout=timeout,
        )
    if result.returncode != 0:
        raise RuntimeError(f"{name} failed, see {log}")
    seconds, rss = timing.read_text().split()
    return {"seconds": float(seconds), "max_process_rss_kib": int(rss)}


def change(path, old, new):
    data = path.read_text(encoding="utf-8")
    if data.count(old) != 1:
        raise RuntimeError(f"{path} does not contain exactly one {old!r}")
    path.write_text(data.replace(old, new), encoding="utf-8")


def exercise(editor, revision, output):
    copy = output / editor
    snapshot(revision, copy)
    if editor == "qt":
        preview = copy / "cpp/desktop/preview.cpp"
        ui = copy / "cpp/desktop/window.cpp"
        old = 'actionButton(fit, sequence, tr("Fit"))'
        directory = copy
        configure = timed("qt-configure", directory,
                          ["cmake", "-S", ".", "-B", "build", "-G", "Ninja", "-DCMAKE_BUILD_TYPE=Release"], output)
        build = ["cmake", "--build", "build", "--parallel", "2"]
    else:
        directory = copy / "prototypes" / editor
        preview = directory / "src/preview.rs"
        if editor == "slint":
            ui = directory / "ui/editor.slint"
            old = 'label: "Fit"'
        else:
            ui = directory / "src/app.rs"
            old = 'ui.button("Fit")'
        configure = None
        build = ["cargo", "build", "--release", "--locked", "--offline", "-j", "2"]
    record = {"revision": revision, "configure": configure}
    record["clean"] = timed(f"{editor}-clean", directory, build, output)
    record["no_change"] = [
        timed(f"{editor}-no-change-{i}", directory, build, output) for i in range(5)
    ]
    # Same one-line source change for the preview translation unit/module.
    data = preview.read_text()
    preview.write_text(data + "\n// Incremental build measurement.\n")
    record["preview_incremental"] = timed(f"{editor}-preview", directory, build, output, timeout=300)

    began = time.monotonic()
    text = re.sub(r'"Fit"', '"Fit Timeline"', old)
    change(ui, old, text)
    record["fit_label_edit_seconds"] = time.monotonic() - began
    record["fit_label_build"] = timed(f"{editor}-fit", directory, build, output, timeout=300)
    record["fit_label_scope"] = "replace one label in the existing UI; verify edit and compile"
    return record


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("egui_revision")
    parser.add_argument("--editors", nargs="+", choices=("qt", "slint", "egui"), default=("qt", "slint", "egui"))
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    revisions = dict(qt=QT, slint=SLINT, egui=args.egui_revision)
    results = {}
    for editor in args.editors:
        results[editor] = exercise(editor, revisions[editor], output)
        (output / "build-comparison.json").write_text(json.dumps(results, indent=2) + "\n")


if __name__ == "__main__":
    main()
