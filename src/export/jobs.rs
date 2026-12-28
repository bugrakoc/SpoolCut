//! Snapshot an export batch before enqueueing. Resolve all cuts and
//! destinations before any file can be published.
use super::*;
use crate::edit::{Span, timeline_at};
use std::{path::PathBuf, sync::Arc};

/// Individual files use numeric suffixes, never untrusted marker names.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    #[default]
    Timeline,
    Clips,
    Chapters,
}

/// Immutable job. The editor may load another project while this waits.
#[derive(Clone)]
pub struct Job {
    edit: Arc<Edit>,
    target: PathBuf,
    format: Container,
    mode: Mode,
    metadata: Metadata,
    replacement: Option<media::SourceIdentity>,
    estimate: Estimate,
    available: u64,
    directory: space::Directory,
}

impl Job {
    /// Catch replacements since preflight, including while editing only text.
    /// Execution still replans with fresh hashes even after this check passes.
    pub fn check_sources(batch: &[Self]) -> Result<()> {
        let mut seen = HashSet::new();
        for job in batch {
            for clip in &job.edit.sequence.clips {
                let source = &job.edit.sources[&clip.source];
                if seen.insert(&source.path) && source.media.is_some() {
                    source.available()?;
                }
            }
            if let (Mode::Replace(path), Some(expected)) = (&job.mode, &job.replacement)
                && media::SourceIdentity::read(&File::open(path).map_err(|e| e.to_string())?)?
                    != *expected
            {
                return Err("Replacement audio changed since preflight".into());
            }
        }
        Ok(())
    }

    /// Retag a prepared batch without repeating packet or destination probes.
    /// Each prior file reserves its output on this same destination volume.
    /// Chapter selection remains part of the background split plan.
    pub fn retag(batch: &[Self], metadata: &Metadata) -> Result<Vec<Self>> {
        let extra = metadata.text_overhead()?;
        let mut jobs = batch.to_vec();
        let Some(first) = jobs.first() else {
            return Ok(jobs);
        };
        let mut free = first.available;
        for job in &mut jobs {
            let old = job.metadata.text_overhead()?;
            job.estimate.retag(old, extra)?;
            job.available = free;
            job.estimate.check(free)?;
            free -= job.estimate.output;
            let chapters = job.metadata.chapters;
            job.metadata = metadata.clone();
            job.metadata.chapters = chapters;
        }
        Ok(jobs)
    }

    /// Reopen this individual output with its original (possibly split)
    /// timeline. Approval and filesystem reservations must be recomputed.
    pub fn settings_snapshot(&self) -> (Arc<Edit>, Container, Mode, Metadata) {
        (
            self.edit.clone(),
            self.format,
            self.mode.clone(),
            self.metadata.clone(),
        )
    }
    /// Resolved parent and an unmodified, unoccupied filename.
    pub fn target(&self) -> &Path {
        &self.target
    }
    /// Preflight estimate, recomputed at execution.
    pub fn estimate(&self) -> Estimate {
        self.estimate
    }
    /// Check a fresh single-volume batch at its intended queue position.
    /// Use the first file's free-space snapshot, before split reservations.
    /// Jobs on other volumes are unaffected. Only published bytes survive
    /// between jobs, and each job needs its own scratch while active.
    pub fn check_queue<'a>(
        batch: &'a [Self],
        pending: impl ExactSizeIterator<Item = &'a Job> + Clone,
        editing: Option<usize>,
        immediate: bool,
    ) -> Result<()> {
        if let Some(index) = editing
            && (batch.len() != 1 || index >= pending.len())
        {
            return Err("Select one pending output to edit".into());
        }
        let Some(first) = batch.first() else {
            return Ok(());
        };
        let position = editing.unwrap_or(if immediate { 0 } else { pending.len() });
        let mut free = first.available;
        for job in pending
            .clone()
            .take(position)
            .chain(batch)
            .chain(pending.skip(position + usize::from(editing.is_some())))
        {
            if job.directory.volume == first.directory.volume {
                job.estimate
                    .check(free)
                    .map_err(|e| format!("{}: {e}", job.target.display()))?;
                free -= job.estimate.output;
            }
        }
        Ok(())
    }

    /// Match queued names without filesystem probes during text edits.
    pub fn same_target(&self, other: &Self) -> bool {
        self.target == other.target
            || (cfg!(windows)
                && self
                    .target
                    .as_os_str()
                    .eq_ignore_ascii_case(other.target.as_os_str()))
    }

    /// Replan and verify independently of any earlier job's outcome.
    pub fn run(&self, cancel: &AtomicBool) -> Result<Export> {
        self.run_with_progress(cancel, |_| {})
    }

    /// Report estimated percentages on the worker thread. Only the returned
    /// result confirms publication, so updates stay below 100.
    pub fn run_with_progress(
        &self,
        cancel: &AtomicBool,
        mut progress: impl FnMut(u8),
    ) -> Result<Export> {
        // A mapped drive may have been reconnected while waiting.
        let parent = self.target.parent().ok_or("Missing output directory")?;
        if space::directory(parent)? != self.directory {
            return Err("Output directory changed since preflight".into());
        }
        export_with(
            &self.edit,
            self.format,
            &self.target,
            &self.mode,
            &self.metadata,
            self.replacement.as_ref(),
            cancel,
            &mut progress,
        )
    }
}

/// Exact inverse of the editor's forward mapping, including CFR grid timing.
/// A marker between safe cuts is never rounded or silently moved.
fn boundary(edit: &Edit, clip: &crate::edit::Clip, span: Span, time: Time) -> Result<i64> {
    if time == span.start {
        return Ok(clip.start);
    }
    if time == span.end {
        return Ok(clip.end);
    }
    let media = edit.sources[&clip.source].cached_media()?;
    media
        .boundaries
        .iter()
        .copied()
        .find(|&pts| {
            pts > clip.start && pts < clip.end && timeline_at(clip, span, media, pts) == Some(time)
        })
        .ok_or_else(|| {
            format!(
                "Move marker at {time} s to an exact safe cut or clip join. No snapping applied."
            )
        })
}

/// Intersect each half-open interval with the original spans. Latch the
/// original rate so changing the first source cannot change playback speed.
fn parts(edit: Arc<Edit>, scope: Scope, embed: bool) -> Result<Vec<Arc<Edit>>> {
    let sequence = &edit.sequence;
    let spans = sequence.spans(&edit.sources)?;
    let end = spans.last().ok_or("Empty timeline")?.end;
    if embed || scope == Scope::Chapters {
        sequence.validate_markers()?;
        if sequence.markers.is_empty() || sequence.markers.iter().any(|m| m.position >= end) {
            return Err("Add markers strictly before the timeline end".into());
        }
    }
    if scope == Scope::Timeline {
        return Ok(vec![edit]);
    }
    let mut starts = vec![Time::ZERO];
    match scope {
        Scope::Chapters => starts.extend(
            sequence
                .markers
                .iter()
                .map(|m| m.position)
                .filter(|&t| t > Time::ZERO),
        ),
        Scope::Clips => starts.extend(spans.iter().skip(1).map(|s| s.start)),
        Scope::Timeline => unreachable!(),
    }
    starts.push(end);
    let mut outputs = Vec::new();
    for pair in starts.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let mut part = Edit::default();
        part.sequence.manual_rate = Some(
            sequence
                .rate(&edit.sources)
                .ok_or("Unknown timeline rate")?,
        );
        for (clip, &span) in sequence.clips.iter().zip(&spans) {
            if span.end <= a || span.start >= b {
                continue;
            }
            let mut cut = clip.clone();
            cut.start = boundary(&edit, clip, span, a.max(span.start))?;
            cut.end = boundary(&edit, clip, span, b.min(span.end))?;
            part.sources
                .insert(clip.source.clone(), edit.sources[&clip.source].clone());
            part.sequence.clips.push(cut);
        }
        if embed {
            for marker in sequence
                .markers
                .iter()
                .filter(|m| m.position >= a && m.position < b)
            {
                let mut local = marker.clone();
                local.position = marker
                    .position
                    .checked_sub(a)
                    .ok_or("Chapter offset overflow")?;
                part.sequence.markers.push(local);
            }
        }
        outputs.push(Arc::new(part));
    }
    Ok(outputs)
}

/// Resolve the parent once so a queued path cannot follow a changed symlink.
fn destination(path: &Path, format: Container) -> Result<PathBuf> {
    format.check_extension(path)?;
    if !path.is_absolute()
        || !path.as_os_str().as_encoded_bytes().ends_with(
            path.file_name()
                .ok_or("Missing output filename")?
                .as_encoded_bytes(),
        )
    {
        return Err("Enter an absolute output path including the filename".into());
    }
    let name = path.file_name().ok_or("Missing output filename")?;
    #[cfg(windows)]
    if path.as_os_str().as_encoded_bytes().ends_with(b"\\") || name.to_string_lossy().contains(':')
    {
        return Err("Invalid Windows output filename".into());
    }
    let parent = process::resolved_path(path.parent().ok_or("Missing output directory")?)
        .map_err(|e| format!("Output directory: {e}"))?;
    Ok(parent.join(name))
}

/// Plan each file with the actual muxers and retained packets. Sequential
/// jobs keep earlier outputs but release temporary files between runs.
pub fn preflight(
    edit: Arc<Edit>,
    format: Container,
    path: &Path,
    mode: &Mode,
    metadata: &Metadata,
    scope: Scope,
    cancel: &AtomicBool,
) -> Result<Vec<Job>> {
    InspectionCache::default().preflight(edit, format, path, mode, metadata, scope, cancel)
}

impl InspectionCache {
    /// Share source evidence across format checks and all split outputs.
    #[allow(clippy::too_many_arguments)]
    pub fn preflight(
        &self,
        edit: Arc<Edit>,
        format: Container,
        path: &Path,
        mode: &Mode,
        metadata: &Metadata,
        scope: Scope,
        cancel: &AtomicBool,
    ) -> Result<Vec<Job>> {
        media::check_cancel(cancel)?;
        let base = destination(path, format)?;
        let parent = base.parent().ok_or("Missing destination directory")?;
        let probe = tempfile::tempdir_in(parent)
            .map_err(|e| format!("Cannot stage in {}: {e}", parent.display()))?;
        let replacement = if let Mode::Replace(path) = mode {
            if scope != Scope::Timeline {
                return Err("Replacement audio requires a single timeline export".into());
            }
            process::local_input(path)?;
            Some(media::SourceIdentity::read(
                &File::open(path).map_err(|e| e.to_string())?,
            )?)
        } else {
            None
        };
        let muxers = available_muxers(cancel)?;
        let mut jobs = Vec::new();
        let mut free = space::available(parent)?;
        let directory = space::directory(parent)?;
        for (i, edit) in parts(edit, scope, metadata.chapters)?
            .into_iter()
            .enumerate()
        {
            media::check_cancel(cancel)?;
            let target = if scope == Scope::Timeline {
                base.clone()
            } else {
                let mut stem = base.file_stem().ok_or("Missing base name")?.to_owned();
                stem.push(format!("-{:03}.{}", i + 1, format.extension()));
                base.with_file_name(stem)
            };
            match target.symlink_metadata() {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                Err(e) => return Err(e.to_string()),
                Ok(_) => {
                    return Err(format!(
                        "{} already exists. Choose another name.",
                        target.display()
                    ));
                }
            }
            // Probe publication inside an owned directory. This also catches
            // unsupported filenames and filesystems without hard links.
            let file = tempfile::NamedTempFile::new_in(probe.path())
                .map_err(|e| e.to_string())?
                .into_temp_path();
            publish(&file, &probe.path().join(target.file_name().unwrap()))?;
            let mut tags = metadata.clone();
            tags.chapters &= !edit.sequence.markers.is_empty();
            let check = || -> Result<Estimate> {
                let mut plan = plan::prepare_cached(&edit, false, cancel, mode, Some(self))?;
                plan.declaration = check_format(&plan, format, &muxers, cancel)?;
                let annotations = tags.prepare(&edit, format, &plan)?;
                let size = space::estimate(&plan, format, &annotations)?;
                size.check(free)?;
                Ok(size)
            };
            let estimate = check().map_err(|e| format!("{}: {e}", target.display()))?;
            jobs.push(Job {
                available: free,
                directory,
                edit,
                target,
                format,
                mode: mode.clone(),
                metadata: tags,
                replacement: replacement.clone(),
                estimate,
            });
            free -= estimate.output;
        }
        Ok(jobs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::{Clip, Marker, Source};
    static RUN: AtomicBool = AtomicBool::new(false);

    /// Two adjacent edited seconds followed by a repeated second. This
    /// exposes accidental whole-source export and incorrect local offsets.
    fn fixture(dir: &Path) -> Edit {
        let path = dir.join("media.mp4");
        fs::copy("tests/media/export-a.mp4", &path).unwrap();
        let media = media::inspect(&path, &RUN).unwrap();
        let mut edit = Edit::default();
        let source = edit.import(Source::new(path, Some(Arc::new(media)), None));
        for (id, end) in [(1, 72000), (2, 48000)] {
            edit.sequence.clips.push(Clip {
                id,
                source: source.clone(),
                start: 24000,
                end,
            });
        }
        edit.sequence.markers.push(Marker {
            position: Time::ONE,
            name: "A = #1; ü \\ Path".into(),
            color: [0; 3],
        });
        edit
    }

    #[test]
    fn paths_require_a_matching_absolute_filename() {
        let dir = tempfile::tempdir().unwrap();
        for path in [
            PathBuf::from("out.mp4"),
            dir.path().join("out.mov"),
            dir.path().join("no-dir/out.mp4"),
            dir.path().join("out.mp4/."),
        ] {
            assert!(destination(&path, Container::Mp4).is_err());
        }
    }

    #[test]
    fn exact_split_crosses_join_and_rejects_unsafe_markers() {
        let dir = tempfile::tempdir().unwrap();
        let mut edit = fixture(dir.path());
        edit.sequence.manual_rate = Some(Time::integer(30));
        edit.sequence.markers[0].position = Time::new(4, 5).unwrap();
        let edit = Arc::new(edit);
        let jobs = preflight(
            edit.clone(),
            Container::Matroska,
            &dir.path().join("chapter.mkv"),
            &Mode::Video,
            &Metadata {
                chapters: true,
                ..Default::default()
            },
            Scope::Chapters,
            &RUN,
        )
        .unwrap();
        for (job, count) in jobs.iter().zip([24, 48]) {
            let report = job.run(&RUN).unwrap().report;
            assert!(report.contains(&format!("{count} copied packets")));
            assert!(report.contains("30/1 FPS"));
            assert!(report.contains("(direct remux)"));
        }
        let split = parts(edit, Scope::Chapters, true).unwrap();
        assert_eq!(split.len(), 2);
        assert_eq!(split[0].sequence.clips[0].end, 48000);
        assert_eq!(split[1].sequence.clips[0].start, 48000);
        assert_eq!(split[1].sequence.clips.len(), 2);
        assert_eq!(split[1].sequence.markers[0].position, Time::ZERO);
        assert_eq!(split[1].sequence.manual_rate, Some(Time::integer(30)));
        let mut edit = fixture(dir.path());
        edit.sequence.markers[0].position = Time::new(1, 2).unwrap();
        assert!(parts(Arc::new(edit), Scope::Chapters, false).is_err());
        let mut edit = fixture(dir.path());
        edit.sequence.markers[0].position = Time::integer(3);
        assert!(parts(Arc::new(edit), Scope::Timeline, true).is_err());
    }

    #[test]
    fn annotated_files_round_trip_and_report_verified_sizes() {
        let dir = tempfile::tempdir().unwrap();
        let mut edit = fixture(dir.path());
        // A second chapter between packet ticks catches accidental rounding
        // to the video or Matroska millisecond clock.
        edit.sequence.markers.push(Marker {
            position: Time::new(1_500_000_001, 1_000_000_000).unwrap(),
            name: "Second".into(),
            color: [0; 3],
        });
        let edit = Arc::new(edit);
        for format in Container::VIDEO {
            let path = dir.path().join("export").with_extension(format.extension());
            let mut tags = Metadata {
                title: "Tést".into(),
                author: "Ü".into(),
                description: "a=b; #2".into(),
                chapters: true,
            };
            if format != Container::Matroska {
                assert!(
                    preflight(
                        edit.clone(),
                        format,
                        &path,
                        &Mode::Video,
                        &tags,
                        Scope::Timeline,
                        &RUN
                    )
                    .is_err()
                );
                tags.chapters = false;
            }
            let jobs = preflight(
                edit.clone(),
                format,
                &path,
                &Mode::Video,
                &tags,
                Scope::Timeline,
                &RUN,
            )
            .unwrap();
            let job = &jobs[0];
            let size = job.estimate();
            assert!(size.output > 65536 && size.temporary == 65536);
            assert!(size.check(size.peak() - 1).is_err());
            size.check(size.peak()).unwrap();
            let done = job.run(&RUN).unwrap();
            assert!(done.report.contains("72 copied packets"));
            assert!(done.report.contains("(direct remux)"));
            assert!(done.report.contains("Audio — omitted"));
            assert!(done.report.contains(&format!(
                "verified file {} bytes",
                path.metadata().unwrap().len()
            )));
            assert!(job.run(&RUN).is_err());
        }
    }

    /// Make a single job scratch-heavy. Running it first releases the
    /// scratch in time for the other output, while appending it cannot fit.
    #[test]
    fn queue_peak_follows_position_and_volume() {
        let dir = tempfile::tempdir().unwrap();
        let mut jobs = preflight(
            Arc::new(fixture(dir.path())),
            Container::Matroska,
            &dir.path().join("queue.mkv"),
            &Mode::Video,
            &Metadata::default(),
            Scope::Clips,
            &RUN,
        )
        .unwrap();
        let mut candidate = jobs.remove(0);
        candidate.estimate.temporary += jobs[0].estimate.output;
        candidate.available = candidate.estimate.peak();
        let batch = std::slice::from_ref(&candidate);
        assert!(Job::check_queue(batch, jobs.iter(), None, true).is_ok());
        assert!(Job::check_queue(batch, jobs.iter(), None, false).is_err());
        jobs.insert(0, candidate.clone());
        assert!(Job::check_queue(batch, jobs.iter(), Some(0), false).is_ok());
        jobs[1].estimate.temporary += 1;
        assert!(Job::check_queue(batch, jobs.iter(), Some(0), false).is_err());
        jobs[1].directory.volume ^= 1;
        assert!(Job::check_queue(batch, jobs.iter(), Some(0), false).is_ok());
    }

    /// Remove native decode evidence from a prepared plan to exercise the
    /// segmented budget without relying on demuxer-specific DTS recovery.
    #[test]
    fn streaming_counts_repeated_video_once_per_selected_picture() {
        let dir = tempfile::tempdir().unwrap();
        let edit = fixture(dir.path());
        let mut plan = plan::prepare_mode(&edit, false, &RUN, &Mode::Video).unwrap();
        let estimate =
            |plan: &Plan| space::estimate(plan, Container::Matroska, &Default::default()).unwrap();
        let before = estimate(&plan);
        assert!(before.direct);
        let clip = &plan.clips[0];
        let source = plan.sources.get_mut(&clip.clip.source).unwrap();
        let packet = &mut source.video_packets[clip.video.start];
        packet.size = (packet.bytes().unwrap() + 1000000).to_string();
        let streamed = estimate(&plan);
        assert_eq!(streamed.peak(), before.peak() + 2000000);
        assert_eq!(streamed.temporary, before.temporary);
        let clip = &mut plan.clips[0];
        clip.grid = None;
        plan.sources
            .get_mut(&clip.clip.source)
            .unwrap()
            .video_packets[clip.video.start]
            .dts = None;
        let segmented = estimate(&plan);
        assert!(!segmented.direct);
        assert_eq!(segmented.output, streamed.output);
        assert!(segmented.temporary > streamed.output);
        assert!(segmented.check(streamed.peak()).is_err());
    }

    /// A mounted drive can point somewhere else between preflight and Run.
    #[test]
    fn queued_job_refuses_a_replaced_output_directory() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("output");
        fs::create_dir(&output).unwrap();
        let jobs = preflight(
            Arc::new(fixture(dir.path())),
            Container::Matroska,
            &output.join("test.mkv"),
            &Mode::Video,
            &Metadata::default(),
            Scope::Timeline,
            &RUN,
        )
        .unwrap();
        fs::rename(&output, dir.path().join("old")).unwrap();
        fs::create_dir(&output).unwrap();
        assert!(matches!(jobs[0].run(&RUN), Err(e) if e.contains("directory changed")));
        assert_eq!(fs::read_dir(output).unwrap().count(), 0);
    }

    #[test]
    fn individual_jobs_preserve_cuts_check_collisions_and_recheck_sources() {
        let dir = tempfile::tempdir().unwrap();
        let edit = Arc::new(fixture(dir.path()));
        let path = dir.path().join("out.mkv");
        let prepare = |scope| {
            preflight(
                edit.clone(),
                Container::Matroska,
                &path,
                &Mode::Video,
                &Metadata::default(),
                scope,
                &RUN,
            )
        };
        let jobs = prepare(Scope::Clips).unwrap();
        assert_eq!(jobs.len(), 2);
        let mut later = prepare(Scope::Timeline).unwrap();
        later[0].available = later[0].estimate.peak();
        assert!(Job::check_queue(&later, jobs.iter(), None, false).is_err());
        assert_eq!(
            jobs[0].target(),
            dir.path().canonicalize().unwrap().join("out-001.mkv")
        );
        assert_eq!(jobs[1].edit.sequence.clips[0], edit.sequence.clips[1]);
        assert!(jobs[0].run(&AtomicBool::new(true)).is_err());
        assert!(!jobs[0].target().exists());
        fs::write(jobs[1].target(), b"keep").unwrap();
        assert!(prepare(Scope::Clips).is_err());
        assert!(jobs[1].run(&RUN).is_err());
        assert_eq!(fs::read(jobs[1].target()).unwrap(), b"keep");
        assert!(
            jobs[0]
                .run(&RUN)
                .unwrap()
                .report
                .contains("48 copied packets")
        );
        let job = prepare(Scope::Timeline).unwrap();
        fs::write(dir.path().join("media.mp4"), b"changed").unwrap();
        assert!(job[0].run(&RUN).is_err());
        assert!(!path.exists());
    }
}
