//! Explicit container tags and exact Matroska chapters. Probe the staged
//! file because a muxer can silently discard an unsupported tag.
use super::*;

/// Empty fields omit the corresponding tag. Source tags are never inherited.
#[derive(serde::Serialize, serde::Deserialize, Clone, Default, Debug, PartialEq, Eq)]
pub struct Metadata {
    pub title: String,
    pub author: String,
    pub description: String,
    pub chapters: bool,
}

/// Matroska stores chapter offsets in nanoseconds, independently of packet ticks.
#[derive(Default)]
pub(super) struct Annotations {
    tags: Vec<(&'static str, String)>,
    pub(super) chapters: Vec<(i64, i64, String)>,
}

fn nanoseconds(time: Time) -> Result<i64> {
    let ns = time
        .scaled(1_000_000_000)
        .ok_or("Chapter timestamp overflow")?;
    if Time::new(ns, 1_000_000_000) != Some(time) {
        return Err(format!(
            "Chapter time {time} cannot be represented exactly in nanoseconds"
        ));
    }
    Ok(ns)
}

impl Metadata {
    /// Validate text without consulting media or the destination filesystem.
    pub fn text_overhead(&self) -> Result<u64> {
        Ok(self.tags()?.overhead())
    }

    fn tags(&self) -> Result<Annotations> {
        let mut data = Annotations::default();
        for (key, value) in [
            ("title", &self.title),
            ("artist", &self.author),
            ("comment", &self.description),
        ] {
            if value.is_empty() {
                continue;
            }
            if value.len() > 4096 || value.contains(char::is_control) {
                return Err(format!("Use single-line {key} text up to 4096 UTF-8 bytes"));
            }
            data.tags.push((key, value.clone()));
        }
        Ok(data)
    }

    /// Map user-facing names to portable FFmpeg fields. ISO chapter tracks
    /// would add a data stream outside the verified media layout.
    pub(super) fn prepare(
        &self,
        edit: &Edit,
        format: Container,
        plan: &Plan,
    ) -> Result<Annotations> {
        let mut data = self.tags()?;
        if self.chapters {
            if !format.is_matroska() {
                return Err("Choose MKV or MKA to embed chapters".into());
            }
            edit.sequence.validate_markers()?;
            let markers = &edit.sequence.markers;
            if markers.is_empty() {
                return Err("Add timeline markers to embed chapters".into());
            }
            for (i, m) in markers.iter().enumerate() {
                if m.position >= plan.exact_duration
                    || m.name.contains(char::is_control)
                    || m.name.trim() != m.name
                    || m.name.len() > 4096
                {
                    return Err(format!(
                        "Chapter {} needs a single-line name without outer spaces (≤4096 bytes) and a position before the timeline end",
                        i + 1
                    ));
                }
                let end = markers
                    .get(i + 1)
                    .map_or(plan.exact_duration, |next| next.position);
                data.chapters
                    .push((nanoseconds(m.position)?, nanoseconds(end)?, m.name.clone()));
            }
        }
        Ok(data)
    }
}

impl Annotations {
    /// Include room for escaping, chapter elements and their indexes.
    pub(super) fn overhead(&self) -> u64 {
        self.tags
            .iter()
            .map(|(_, v)| v.len() as u64 + 128)
            .sum::<u64>()
            + self.chapter_overhead()
    }

    /// Only segmented joins need a separate chapter input file.
    pub(super) fn chapter_overhead(&self) -> u64 {
        self.chapters
            .iter()
            .map(|(_, _, v)| 2 * v.len() as u64 + 256)
            .sum::<u64>()
    }

    /// Keep arbitrary marker text out of the concat manifest. Use a separate
    /// ffmetadata input after all other inputs and before output options.
    pub(super) fn apply(&self, cmd: &mut Command, output: &Path, track: bool) -> Result<()> {
        if !self.chapters.is_empty() {
            // Unqualified -map_metadata -1 would also strip chapter titles.
            let mut text = String::from(";FFMETADATA1\n");
            for (start, end, title) in &self.chapters {
                text.push_str(&format!(
                    "[CHAPTER]\nTIMEBASE=1/1000000000\nSTART={start}\nEND={end}\ntitle="
                ));
                for c in title.chars() {
                    if "\\=;#".contains(c) {
                        text.push('\\');
                    }
                    text.push(c);
                }
                text.push('\n');
            }
            let path = output.with_extension("ffmeta");
            fs::write(&path, text).map_err(|e| e.to_string())?;
            cmd.args(["-protocol_whitelist", "file", "-f", "ffmetadata", "-i"])
                .arg(path)
                .args([
                    "-map_chapters",
                    if track { "2" } else { "1" },
                    "-map_metadata:g",
                    "-1",
                ]);
        } else {
            cmd.args(["-map_metadata", "-1", "-map_chapters", "-1"]);
        }
        for (key, value) in &self.tags {
            cmd.arg("-metadata").arg(format!("{key}={value}"));
        }
        Ok(())
    }

    /// Compare decoded strings and both ends of each chapter before publication.
    pub(super) fn verify(&self, path: &Path, cancel: &AtomicBool) -> Result<()> {
        if self.tags.is_empty() && self.chapters.is_empty() {
            return Ok(());
        }
        let mut cmd = Command::new(process::tool("ffprobe"));
        cmd.args([
            "-v",
            "error",
            "-show_entries",
            "format_tags:chapter=start,end,time_base:chapter_tags=title",
            "-of",
            "json",
        ]);
        media::input(&mut cmd, path)?;
        let probe: serde_json::Value = serde_json::from_slice(&media::execute(
            cmd,
            cancel,
            1_000_000 + self.overhead() * 6,
        )?)
        .map_err(|e| e.to_string())?;
        for (key, value) in &self.tags {
            if !probe["format"]["tags"].as_object().is_some_and(|tags| {
                tags.iter()
                    .any(|(k, v)| k.eq_ignore_ascii_case(key) && v.as_str() == Some(value))
            }) {
                return Err(format!("Muxer did not preserve {key} metadata"));
            }
        }
        let chapters = probe["chapters"].as_array().ok_or("Missing chapter list")?;
        if chapters.len() != self.chapters.len() {
            return Err("Chapter count changed".into());
        }
        for (actual, (start, end, title)) in chapters.iter().zip(&self.chapters) {
            if actual["time_base"] != "1/1000000000"
                || actual["start"] != *start
                || actual["end"] != *end
                || actual["tags"]["title"].as_str() != Some(title)
            {
                return Err(format!("Chapter timing or title changed for {title}"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_fractional_nanoseconds_without_rounding() {
        assert_eq!(nanoseconds(Time::new(1, 8).unwrap()), Ok(125000000));
        assert!(nanoseconds(Time::new(1, 3).unwrap()).is_err());
    }
}
