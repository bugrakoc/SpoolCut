//! Private JSON-lines contract. One handshake and one immutable timeline per
//! process. Paths are local to the inherited working directory.
use super::{Container, Export, Metadata, Mode};
use crate::{edit::Sequence, media::SourceIdentity, process::Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::{BufRead, Read, Write},
    path::PathBuf,
};

/// Bump when changing the wire contract, even within one release.
pub const VERSION: u32 = 1;

/// Only referenced sources cross the pipe. The worker always reindexes them.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub sequence: Sequence,
    pub sources: BTreeMap<String, (PathBuf, Option<SourceIdentity>)>,
    pub format: Container,
    pub mode: Mode,
    pub metadata: Metadata,
    pub replacement: Option<SourceIdentity>,
    pub target: PathBuf,
    pub stage: PathBuf,
}

/// Every line carries both versions so stale binaries fail closed.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame<T> {
    protocol: u32,
    version: String,
    message: T,
}

/// The only valid follow-up to a job is cancellation. EOF also cancels.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Command {
    Start(Box<Request>),
    Cancel,
}

/// Completion confirms verification. Publication requires a clean exit too.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    Ready,
    Progress(u8),
    Error(String),
    Complete(Export),
}

/// Flush each frame so a peer awaiting a handshake cannot deadlock.
pub fn send(out: &mut impl Write, message: impl Serialize) -> Result<()> {
    let mut bytes = serde_json::to_vec(&Frame {
        protocol: VERSION,
        version: env!("CARGO_PKG_VERSION").into(),
        message,
    })
    .map_err(|e| format!("Encoding export message: {e}"))?;
    bytes.push(b'\n');
    out.write_all(&bytes)
        .and_then(|_| out.flush())
        .map_err(|e| format!("Writing export message: {e}"))
}

/// A partial final line cannot authorize a job or publication.
pub fn receive<T: serde::de::DeserializeOwned>(input: &mut impl BufRead, limit: u64) -> Result<T> {
    let mut line = Vec::new();
    input
        .take(limit)
        .read_until(b'\n', &mut line)
        .map_err(|e| e.to_string())?;
    if line.last() != Some(&b'\n') {
        return Err("Export worker disconnected or message exceeded limit".into());
    }
    let frame: Frame<T> =
        serde_json::from_slice(&line).map_err(|e| format!("Invalid export message: {e}"))?;
    if frame.protocol != VERSION || frame.version != env!("CARGO_PKG_VERSION") {
        return Err(
            "Incompatible spoolcut-export worker. Install matching SpoolCut binaries.".into(),
        );
    }
    Ok(frame.message)
}
