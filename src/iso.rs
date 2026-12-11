// SPDX-License-Identifier: GPL-3.0-only
//! Read the ISO sample tables FFprobe may omit for fragmented AAC.
//!
//! This is a narrow box reader, not a general-purpose demuxer. Unsupported
//! fragment layouts cannot supply additional timing evidence.
use crate::{media::check_cancel, process::Result};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
    sync::atomic::AtomicBool,
};

/// Half-open byte range containing a box payload, excluding its header.
#[derive(Clone, Copy)]
pub(crate) struct Atom {
    pub payload: u64,
    pub end: u64,
}

impl Atom {
    /// Treats the entire file as the outermost range.
    pub(crate) fn root(file: &File) -> Result<Self> {
        Ok(Self {
            payload: 0,
            end: file.metadata().map_err(|error| error.to_string())?.len(),
        })
    }

    /// Advances past a fixed prefix without leaving the enclosing box.
    pub(crate) fn skip(self, bytes: u64) -> Result<Self> {
        if self.end - self.payload < bytes {
            return Err("Truncated ISO media box".into());
        }
        Ok(Self {
            payload: self.payload + bytes,
            ..self
        })
    }

    /// Walks immediate children, handling 32-bit, extended and to-end sizes.
    /// Rejects truncated boxes and sizes that escape the parent range.
    pub(crate) fn children(self, file: &mut File, name: &[u8; 4]) -> Result<Vec<Self>> {
        let mut result = Vec::new();
        let mut cursor = self.payload;
        while cursor < self.end {
            if self.end - cursor < 8 {
                return Err("Truncated ISO media box header".into());
            }
            let mut header = [0; 8];
            read(file, cursor, &mut header)?;
            let mut length = u64::from(u32::from_be_bytes(header[..4].try_into().unwrap()));
            let mut prefix = 8;
            if length == 1 {
                if self.end - cursor < 16 {
                    return Err("Truncated extended ISO media box header".into());
                }
                let mut extended = [0; 8];
                read(file, cursor + 8, &mut extended)?;
                length = u64::from_be_bytes(extended);
                prefix = 16;
            } else if length == 0 {
                length = self.end - cursor;
            }
            if length < prefix || length > self.end - cursor {
                return Err("Invalid ISO media box size".into());
            }
            if &header[4..] == name {
                result.push(Self {
                    payload: cursor + prefix,
                    end: cursor + length,
                });
            }
            cursor += length;
        }
        Ok(result)
    }

    /// Requires exactly one matching child where the layout is unambiguous.
    pub(crate) fn child(self, file: &mut File, name: &[u8; 4]) -> Result<Self> {
        let children = self.children(file, name)?;
        if let [child] = children.as_slice() {
            return Ok(*child);
        }
        Err(format!(
            "Expected one ISO {} box",
            String::from_utf8_lossy(name)
        ))
    }

    /// Reads a big-endian field after checking its enclosing payload bounds.
    fn word(self, file: &mut File, offset: u64) -> Result<u32> {
        let location = self.skip(offset)?.payload;
        if self.end - location < 4 {
            return Err("Truncated ISO media field".into());
        }
        let mut bytes = [0; 4];
        read(file, location, &mut bytes)?;
        Ok(u32::from_be_bytes(bytes))
    }
}

/// Reads exactly the requested bytes at an absolute file offset.
pub(crate) fn read(file: &mut File, offset: u64, output: &mut [u8]) -> Result<()> {
    file.seek(SeekFrom::Start(offset))
        .and_then(|_| file.read_exact(output))
        .map_err(|error| error.to_string())
}

/// Accepts only the narrow edit-list layouts usable as untrimmed timing
/// evidence: unit playback rate, zero media start and an optional empty edit.
fn untrimmed_edits(file: &mut File, track: Atom) -> Result<bool> {
    let edits = track.children(file, b"edts")?;
    let edit = match edits.as_slice() {
        [] => return Ok(true),
        [edit] => *edit,
        _ => return Ok(false),
    };
    let list = edit.child(file, b"elst")?;
    // Version 0 uses 32-bit duration/time fields; version 1 uses 64-bit fields.
    let width = match list.word(file, 0)? {
        0 => 4,
        0x01000000 => 8,
        _ => return Ok(false),
    };
    let count = list.word(file, 4)?;
    if !matches!(count, 1 | 2) {
        return Ok(false);
    }
    for i in 0..count {
        let position = 8 + u64::from(i) * (2 * width + 4);
        let empty = count == 2 && i == 0;
        if list.word(file, position + 2 * width)? != 0x10000 {
            return Ok(false);
        }
        for word in (0..width).step_by(4) {
            if (!empty && list.word(file, position + word)? != 0)
                || list.word(file, position + width + word)? != if empty { u32::MAX } else { 0 }
            {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// Requires a cover-art metadata box and nonzero explicit media timescales.
pub(crate) fn verify_cover_art(path: &Path) -> Result<()> {
    let mut file = File::open(path).map_err(|error| error.to_string())?;
    let movie = Atom::root(&file)?.child(&mut file, b"moov")?;
    movie
        .child(&mut file, b"udta")?
        .child(&mut file, b"meta")?
        .skip(4)?
        .child(&mut file, b"ilst")?
        .child(&mut file, b"covr")?;
    let tracks = movie.children(&mut file, b"trak")?;
    if tracks.is_empty() {
        return Err("Cover art source has no media tracks".into());
    }
    for track in tracks {
        let clock = track.child(&mut file, b"mdia")?.child(&mut file, b"mdhd")?;
        // Creation and modification timestamps occupy more bytes in version 1.
        let offset = match clock.word(&mut file, 0)? >> 24 {
            0 => 12,
            1 => 20,
            _ => return Err("Unknown ISO media clock version".into()),
        };
        if clock.word(&mut file, offset)? == 0 {
            return Err("Source media track has no explicit timescale".into());
        }
    }
    Ok(())
}

/// Recovers fragmented AAC sample durations in the audio sample-rate clock.
/// An empty result means the supported layout could not establish durations
/// for exactly the requested packet count; malformed reads may return errors.
pub(crate) fn aac_durations(
    path: &Path,
    rate: i64,
    packets: usize,
    cancel: &AtomicBool,
) -> Result<Vec<u32>> {
    let mut file = File::open(path).map_err(|error| error.to_string())?;
    let root = Atom::root(&file)?;
    let fragments = root.children(&mut file, b"moof")?;
    if fragments.is_empty() {
        return Ok(vec![]);
    }
    let movie = root.child(&mut file, b"moov")?;
    let mut track_id = 0;
    for track in movie.children(&mut file, b"trak")? {
        let media = track.child(&mut file, b"mdia")?;
        if media.child(&mut file, b"hdlr")?.word(&mut file, 8)? != u32::from_be_bytes(*b"soun") {
            continue;
        }
        let header = track.child(&mut file, b"tkhd")?;
        let clock = media.child(&mut file, b"mdhd")?;
        let version = |file: &mut File, atom: Atom| -> Result<u64> {
            match atom.word(file, 0)? >> 24 {
                0 => Ok(12),
                1 => Ok(20),
                _ => Err("Unknown ISO track header version".into()),
            }
        };
        let clock_offset = version(&mut file, clock)?;
        let table = media.child(&mut file, b"minf")?.child(&mut file, b"stbl")?;
        // Only one untrimmed audio track with matching timescale and no
        // non-fragmented samples is eligible for this supplemental evidence.
        if track_id != 0
            || !untrimmed_edits(&mut file, track)?
            || i64::from(clock.word(&mut file, clock_offset)?) != rate
            || table.child(&mut file, b"stsz")?.word(&mut file, 8)? != 0
        {
            return Ok(vec![]);
        }
        let header_offset = version(&mut file, header)?;
        track_id = header.word(&mut file, header_offset)?;
    }
    if track_id == 0 {
        return Ok(vec![]);
    }
    // trex supplies the track default, overridden by tfhd or per-sample trun
    // durations when the corresponding flags are present.
    let mut track_default = 0;
    for defaults in movie
        .child(&mut file, b"mvex")?
        .children(&mut file, b"trex")?
    {
        if defaults.word(&mut file, 4)? == track_id {
            track_default = defaults.word(&mut file, 12)?;
        }
    }
    let mut durations = Vec::with_capacity(packets);
    for fragment in fragments {
        check_cancel(cancel)?;
        for track in fragment.children(&mut file, b"traf")? {
            let header = track.child(&mut file, b"tfhd")?;
            if header.word(&mut file, 4)? != track_id {
                continue;
            }
            let flags = header.word(&mut file, 0)?;
            // Optional base-data-offset and sample-description-index fields
            // precede the default sample duration in tfhd.
            let default = if flags & 8 != 0 {
                header.word(
                    &mut file,
                    8 + 8 * u64::from(flags & 1 != 0) + 4 * u64::from(flags & 2 != 0),
                )?
            } else {
                track_default
            };
            for run in track.children(&mut file, b"trun")? {
                let fields = run.word(&mut file, 0)?;
                let count = run.word(&mut file, 4)? as usize;
                if count == 0 {
                    continue;
                }
                // Skip optional run-level fields, then derive each sample's
                // record width from the four per-sample presence flags.
                let start = 8 + 4 * u64::from(fields & 1 != 0) + 4 * u64::from(fields & 4 != 0);
                let stride = 4 * u64::from((fields & 0xf00).count_ones());
                if count > packets - durations.len()
                    || run.end - run.payload != start + count as u64 * stride
                {
                    return Ok(vec![]);
                }
                if fields & 0x100 != 0 {
                    for i in 0..count as u64 {
                        check_cancel(cancel)?;
                        durations.push(run.word(&mut file, start + i * stride)?);
                    }
                } else {
                    durations.resize(durations.len() + count, default);
                }
            }
        }
    }
    // Never return a partial table as though it described every probed packet.
    if durations.len() != packets {
        durations.clear();
    }
    Ok(durations)
}
