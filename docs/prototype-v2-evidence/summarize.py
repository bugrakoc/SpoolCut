#!/usr/bin/env python3
"""Summarize the retained sequential resource and profiling trials."""
import csv
import json
from pathlib import Path
import statistics


def describe(values):
    return {"median": statistics.median(values), "min": min(values), "max": max(values),
            "samples": len(values)} if values else None


def paired(path):
    with path.open(newline="") as stream:
        rows = list(csv.DictReader(stream))
    result = {}
    for name in dict.fromkeys(row["candidate"] for row in rows):
        candidate = [row for row in rows if row["candidate"] == name]
        stages = {}
        for stage in ("startup", "first_preview", "idle_empty", "idle_loaded", "playback"):
            selected = [row for row in candidate if row["phase"] == stage]
            if stage == "startup":
                stages["first_observed_startup_ms"] = float(selected.pop(0)["milliseconds"])
            metrics = {}
            for key in ("milliseconds", "cpu_pct_one_core", "rss_kib", "pss_kib"):
                values = [float(row[key]) for row in selected if row[key]]
                if values:
                    metrics[key] = describe(values)
            if stage == "playback":
                metrics["changed_picture_samples"] = sum(row["changed_preview"] == "True" for row in selected)
                metrics["all_picture_samples"] = len(selected)
            stages[stage] = metrics
        stages["errors"] = [row["detail"] for row in candidate if row["phase"] == "error"]
        result[name] = stages
    return result


def profiling(path):
    runs = []
    for line in path.read_text().splitlines():
        if line.startswith("mode="):
            run = dict(part.split("=", 1) for part in line.split())
            runs.append(run)
        elif line.startswith("status="):
            run["status"] = int(line.split("=", 1)[1])
        elif line.startswith('{"data"'):
            event = json.loads(line)
            key, data = event["event"], event["data"]
            if key == "diagnostics":
                run.setdefault("diagnostics", {})[data["phase"]] = data["samples"]
            elif key in {"play_end", "benchmark_passed", "idle_start", "renderer", "validation_failed"}:
                run[key] = data
    return runs


if __name__ == "__main__":
    evidence = Path(__file__).resolve().parent
    print(json.dumps({"matched_software": paired(evidence / "measurements.csv"),
                      "v1_profile": profiling(evidence / "v1-profile-isolated-wayland.txt"),
                      "candidate_profile": profiling(evidence / "candidate-profile-isolated-wayland.txt")},
                     indent=2))
