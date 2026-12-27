//! Compatibility checks against the released Qt CLI, not a second editor
//! implementation. The ignored integration test requires the external oracle.
use serde_json::{Value, json};
use spoolcut::{edit::Edit, project, timing::Time};
use std::{
    env,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::AtomicBool,
};

fn qt_cli(oracle: &Path, cwd: &Path) -> Command {
    let mut command = Command::new(oracle);
    command.current_dir(cwd);
    if oracle.file_name() == Some(OsStr::new("AppRun")) {
        command.arg("--cli");
    }
    command
}

fn rust_cli(cwd: &Path) -> Command {
    let executable =
        env::var_os("SPOOLCUT_061_CLI").unwrap_or_else(|| env!("CARGO_BIN_EXE_spoolcut").into());
    let mut command = Command::new(executable);
    command.current_dir(cwd);
    command
}

/// Compare compressed payloads and packet clocks independently of the CLI plan.
fn packet_table(path: &Path) -> Value {
    cli_json(
        Command::new(spoolcut::process::tool("ffprobe"))
            .args([
                "-v",
                "error",
                "-show_packets",
                "-show_data_hash",
                "sha256",
                "-show_entries",
                "packet=stream_index,pts,dts,duration,size,flags,data_hash",
                "-of",
                "json",
            ])
            .arg(path),
    )
}

fn stdout(command: &mut Command) -> Vec<u8> {
    let output = command
        .output()
        .unwrap_or_else(|error| panic!("could not run {command:?}: {error}"));
    assert!(
        output.status.success(),
        "{command:?} failed with {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn cli_json(command: &mut Command) -> Value {
    serde_json::from_slice(&stdout(command))
        .unwrap_or_else(|error| panic!("invalid JSON from {command:?}: {error}"))
}

fn rational(value: &Value) -> Time {
    Time::new(
        value["numerator"].as_i64().unwrap(),
        value["denominator"].as_i64().unwrap(),
    )
    .unwrap()
}

/// Ensure project geometry and CLI packet planning agree on exact cuts/rate.
fn assert_timing_matches_plan(edit: &Edit, plan: &Value) {
    let sequence = &edit.sequence;
    assert_eq!(
        sequence.rate(&edit.sources),
        Some(rational(&plan["timeline_fps"]))
    );
    let spans = sequence.spans(&edit.sources).unwrap();
    let planned = plan["clips"].as_array().unwrap();
    assert_eq!(sequence.clips.len(), planned.len());

    let seconds = |micros: &Value| Time::new(micros.as_i64().unwrap(), 1_000_000).unwrap();
    for ((clip, span), planned) in sequence.clips.iter().zip(&spans).zip(planned) {
        assert_eq!(planned["source"], clip.source);
        assert_eq!(planned["in_pts"], clip.start);
        assert_eq!(planned["out_pts"], clip.end);
        assert_eq!(span.start, seconds(&planned["timeline_start_us"]));
        assert_eq!(
            span.end.checked_sub(span.start),
            Some(seconds(&planned["duration_us"]))
        );
        assert_eq!(planned["playback_ratio"], span.speed.to_string());
    }
    assert_eq!(spans.last().unwrap().end, seconds(&plan["duration_us"]));
}

#[test]
#[ignore = "requires the SpoolCut 0.6.0 CLI and the generated avc-aac-ntsc.mp4 fixture"]
fn h264_aac_project_and_cli() {
    let oracle = PathBuf::from(env::var_os("SPOOLCUT_060_CLI").expect("set SPOOLCUT_060_CLI"))
        .canonicalize()
        .expect("locate the SpoolCut 0.6.0 CLI or extracted AppRun");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/avc-aac-ntsc.mp4");
    let temp = tempfile::tempdir().unwrap();
    let cwd = temp.path();
    assert_eq!(
        String::from_utf8(stdout(qt_cli(&oracle, cwd).arg("--version")))
            .unwrap()
            .trim(),
        "SpoolCut 0.6.0"
    );

    let folder = cwd.join("Original project");
    let relative_media = Path::new("footage/Camera ü.mp4");
    let media = folder.join(relative_media);
    fs::create_dir_all(media.parent().unwrap()).unwrap();
    fs::copy(fixture, &media).expect("generate fixtures with scripts/fixtures.py fixtures");

    let qt = cli_json(qt_cli(&oracle, cwd).arg("inspect").arg(&media));
    let rust = cli_json(rust_cli(cwd).arg("inspect").arg(&media));
    assert_eq!(qt["video_codec"], "h264");
    assert_eq!(qt["audio_codec"], "aac");
    assert_eq!(qt["frame_timing"], "cfr");
    assert_eq!(rust, qt);

    let input = folder.join("Timeline.spoolcut.json");
    let mut document = json!({
        "timeline_fps": {"mode": "manual", "rate": "30000/1001"},
        "sources": {"camera": relative_media},
        "clips": [
            {"source": "camera", "in_pts": 30_030, "out_pts": 60_060},
            {"source": "camera", "in_pts": 90_090, "out_pts": 120_120}
        ]
    });
    fs::write(&input, document.to_string()).unwrap();
    let reference = cli_json(qt_cli(&oracle, cwd).arg("plan").arg(&input));
    assert_eq!(cli_json(rust_cli(cwd).arg("plan").arg(&input)), reference);

    assert_eq!(
        reference["clips"][0]["video_packets"],
        json!({"start": 30, "end": 60})
    );
    assert_eq!(
        reference["clips"][0]["audio_packets"],
        json!({"start": 48, "end": 94})
    );
    assert_eq!(
        reference["clips"][1]["video_packets"],
        json!({"start": 90, "end": 120})
    );
    assert_eq!(
        reference["clips"][1]["audio_packets"],
        json!({"start": 142, "end": 188})
    );

    let cancel = AtomicBool::new(false);
    let edit = project::open(&input, &cancel).expect("open the 0.6.0 project with Rust");
    assert_eq!(edit.sequence.manual_rate, Time::new(30_000, 1001));
    assert_timing_matches_plan(&edit, &reference);

    let copy_name = "Rust round trip.spoolcut.json";
    project::save(&folder.join(copy_name), &edit).unwrap();
    // Move both the project and its relative media to test portability.
    let relocated = cwd.join("Relocated project");
    fs::rename(folder, &relocated).unwrap();
    let copy = relocated.join(copy_name);
    let saved: Value = serde_json::from_slice(&fs::read(&copy).unwrap()).unwrap();
    assert_eq!(saved["timeline_fps"], document["timeline_fps"]);
    assert_eq!(saved["clips"], document["clips"]);
    assert_eq!(
        Path::new(saved["sources"]["camera"].as_str().unwrap()),
        relative_media
    );
    assert_eq!(
        cli_json(qt_cli(&oracle, cwd).arg("plan").arg(&copy)),
        reference
    );
    let reopened = project::open(&copy, &cancel).expect("reopen the relocated Rust project");
    assert_timing_matches_plan(&reopened, &reference);

    for extension in ["mkv", "mp4", "mov"] {
        let qt_output = cwd.join(format!("Qt export.{extension}"));
        let rust_output = cwd.join(format!("Rust export ü.{extension}"));
        stdout(
            qt_cli(&oracle, cwd)
                .arg("export")
                .arg(&copy)
                .arg(&qt_output),
        );
        stdout(
            rust_cli(cwd)
                .arg("export")
                .arg(&copy)
                .arg(&rust_output)
                .arg("--copy"),
        );
        assert_eq!(
            packet_table(&rust_output),
            packet_table(&qt_output),
            "{extension}"
        );
        let exported = fs::read(&rust_output).unwrap();
        let retry = rust_cli(cwd)
            .arg("export")
            .arg(&copy)
            .arg(&rust_output)
            .output()
            .unwrap();
        assert!(!retry.status.success());
        assert_eq!(fs::read(&rust_output).unwrap(), exported);
    }

    let old_source = relocated.join(relative_media);
    let moved_source = relocated.join("Moved source ü.mp4");
    fs::rename(&old_source, &moved_source).unwrap();
    let mut missing = project::open(&copy, &cancel).expect("open a project with missing media");
    assert!(missing.sources["camera"].media.is_none());
    let bad = spoolcut::edit::Source::new(
        moved_source.clone(),
        None,
        Some("Replacement is missing".into()),
    );
    assert!(missing.relink("camera", bad).is_err());
    let replacement = spoolcut::edit::Source::new(
        moved_source.clone(),
        Some(std::sync::Arc::new(
            spoolcut::media::inspect(&moved_source, &cancel).unwrap(),
        )),
        None,
    );
    missing
        .relink("camera", replacement)
        .expect("relink the original media");
    project::replace(&copy, &missing).expect("save the relinked project");
    assert_eq!(
        cli_json(qt_cli(&oracle, cwd).arg("plan").arg(&copy)),
        reference
    );
    assert_eq!(cli_json(rust_cli(cwd).arg("plan").arg(&copy)), reference);

    document["sources"]["camera"] = json!("Moved source ü.mp4");

    document["clips"][0]["in_pts"] = json!(31_031);
    let unsafe_cut = relocated.join("Unsafe cut.spoolcut.json");
    fs::write(&unsafe_cut, document.to_string()).unwrap();
    let qt_rejection = qt_cli(&oracle, cwd)
        .arg("plan")
        .arg(&unsafe_cut)
        .output()
        .unwrap();
    assert!(!qt_rejection.status.success());
    assert!(String::from_utf8_lossy(&qt_rejection.stderr).contains("not a safe IDR boundary"));
    let cli_rejection = rust_cli(cwd).arg("plan").arg(&unsafe_cut).output().unwrap();
    assert!(!cli_rejection.status.success());
    assert!(String::from_utf8_lossy(&cli_rejection.stderr).contains("not a safe IDR boundary"));
    let rust_rejection = project::open(&unsafe_cut, &cancel)
        .err()
        .expect("Rust accepted an unsafe cut");
    assert!(
        rust_rejection.contains("closed-IDR boundaries"),
        "{rust_rejection}"
    );
}
