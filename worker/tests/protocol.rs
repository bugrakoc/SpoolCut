//! Run the actual sibling executable, including in a clean cargo test build.
use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
};

#[test]
fn mismatched_job_is_rejected_before_execution() {
    let mut worker = Command::new(env!("CARGO_BIN_EXE_spoolcut-export"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(worker.stdout.take().unwrap()).lines();
    assert!(lines.next().unwrap().unwrap().contains("\"ready\""));
    writeln!(
        worker.stdin.take().unwrap(),
        r#"{{"protocol":0,"version":"old","message":"cancel"}}"#
    )
    .unwrap();
    assert!(lines.next().unwrap().unwrap().contains("Incompatible"));
    assert!(!worker.wait().unwrap().success());
}
