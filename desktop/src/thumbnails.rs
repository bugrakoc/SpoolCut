//! Visible thumbnails from the inspected presentation index and one low-cost
//! FFmpeg worker. Project edits and the libmpv preview own no thumbnail state.

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use spoolcut::{
    edit::{self, Clip, Span},
    media::{Media, SourceIdentity},
    process::{self, Result},
    timing::Time,
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

const SIZE: [usize; 2] = [128, 72];
const RGB_BYTES: usize = SIZE[0] * SIZE[1] * 3;
const CACHE_LIMIT: usize = 96;
const WATCH_INTERVAL: Duration = Duration::from_secs(2);
const RESTART_DELAY: Duration = Duration::from_secs(2);
pub const VISIBLE_LIMIT: usize = 48;
pub const TILE_WIDTH: f64 = 84.0;

/// Immutable inspection identity, stream and clock for a thumbnail source.
/// Relinking to another file creates a different cache identity.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Source {
    path: PathBuf,
    identity: SourceIdentity,
    stream: usize,
    base: Time,
}

impl Source {
    /// Requires an inspected video index and filesystem identity.
    pub fn new(path: &Path, media: &Media) -> Option<Arc<Self>> {
        let (identity, stream) = media.indexed_video()?;
        Some(Arc::new(Self {
            path: path.to_owned(),
            identity: identity.clone(),
            stream,
            base: media.base,
        }))
    }
}

/// Cache key for an exact original presentation timestamp, independent of
/// clip instance, zoom or tile number.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub source: Arc<Source>,
    pub pts: i64,
}

/// Select in presentation order, excluding any picture at the out point.
/// This does not assume a constant sample duration or decode order.
pub fn edge(media: &Media, clip: &Clip, last: bool) -> Option<i64> {
    let frames = &media.frames;
    let start = frames.partition_point(|p| *p < clip.start);
    let end = frames.partition_point(|p| *p < clip.end);
    let retained = frames.get(start..end)?;
    if last {
        retained.last()
    } else {
        retained.first()
    }
    .copied()
}

/// Find the picture presented at the tile's exact timeline center. Video-only
/// CFR gives each picture a full timeline period even on a quantized source
/// clock. The inverse mapping yields original PTS for the decoder.
pub fn sample(media: &Media, clip: &Clip, span: Span, tile: usize, count: usize) -> Option<i64> {
    if tile >= count {
        return None;
    }
    let fraction = Time::new(
        i64::try_from(2 * tile as i128 + 1).ok()?,
        i64::try_from(2 * count as i128).ok()?,
    )?;
    // Use a clip-local clock so a long preceding timeline does not inflate
    // the rational denominator of the sample position.
    let end = span.end.checked_sub(span.start)?;
    let local = Span {
        start: Time::ZERO,
        end,
        speed: span.speed,
    };
    let target = edit::source_ticks_at(clip, local, media, end.checked_mul(fraction)?)?;
    let index = media
        .frames
        .partition_point(|&pts| Time::integer(pts) <= target)
        .checked_sub(1)?;
    let pts = media.frames[index];
    (clip.start <= pts && pts < clip.end).then_some(pts)
}

/// One requested decode with a shared cancellation token.
#[derive(Clone)]
struct Job {
    key: Key,
    cancel: Arc<AtomicBool>,
}

/// Worker-to-UI messages contain bytes or identity changes, never textures.
enum Event {
    Decoded(Key, Arc<AtomicBool>, Option<Vec<u8>>),
    Replaced(Vec<Arc<Source>>),
}

struct WakeOnExit(egui::Context);

impl Drop for WakeOnExit {
    fn drop(&mut self) {
        self.0.request_repaint();
    }
}

/// Single background decoder and bounded job channel. Texture ownership
/// stays on the UI thread; filesystem watching shares only source keys.
struct Worker {
    jobs: SyncSender<Job>,
    events: Receiver<Event>,
    watched: Arc<Mutex<HashSet<Arc<Source>>>>,
    thread: JoinHandle<()>,
}

impl Worker {
    fn start(ctx: egui::Context) -> Option<Self> {
        Self::spawn(ctx, decode)
    }

    fn spawn(
        ctx: egui::Context,
        decode: impl Fn(&Key, &AtomicBool) -> Result<Vec<u8>> + Send + 'static,
    ) -> Option<Self> {
        // A capacity-one channel plus Store's pending slot prevents a burst
        // of scroll events from queueing unbounded FFmpeg work.
        let (jobs, receive) = mpsc::sync_channel::<Job>(1);
        let (send, events) = mpsc::channel();
        let watched = Arc::new(Mutex::new(HashSet::<Arc<Source>>::new()));
        let watch = watched.clone();
        let thread = std::thread::Builder::new()
            .name("timeline-thumbnails".into())
            .spawn(move || {
                // Wake egui even on unwind, after the event sender disconnects.
                let _wake = WakeOnExit(ctx.clone());
                let send = send;
                let mut check_at = Instant::now() + WATCH_INTERVAL;
                loop {
                    match receive.recv_timeout(check_at.saturating_duration_since(Instant::now())) {
                        Ok(job) => {
                            let pixels = match decode(&job.key, &job.cancel) {
                                Ok(bytes) => Some(bytes),
                                Err(reason) => {
                                    if !job.cancel.load(Ordering::Relaxed) {
                                        tracing::debug!(%reason, "Timeline thumbnail unavailable");
                                    }
                                    None
                                }
                            };
                            if send
                                .send(Event::Decoded(job.key, job.cancel, pixels))
                                .is_err()
                            {
                                break;
                            }
                            ctx.request_repaint();
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                    if Instant::now() >= check_at {
                        // Copy only bounded keys and keep filesystem I/O outside the lock.
                        let sources = watch.lock().unwrap().clone();
                        let replaced: Vec<_> = sources
                            .into_iter()
                            .filter(|source| !source.identity.matches(&source.path))
                            .collect();
                        if !replaced.is_empty() {
                            let mut watched = watch.lock().unwrap();
                            watched.retain(|source| !replaced.contains(source));
                            drop(watched);
                            if send.send(Event::Replaced(replaced)).is_err() {
                                break;
                            }
                            ctx.request_repaint();
                        }
                        check_at = Instant::now() + WATCH_INTERVAL;
                    }
                }
            })
            .ok()?;
        Some(Self {
            jobs,
            events,
            watched,
            thread,
        })
    }

    /// The caller cancels the outstanding job before closing its input.
    fn join(self) {
        drop(self.jobs);
        let _ = self.thread.join();
    }
}

/// None is a cached decode failure, avoiding immediate retries every frame.
/// used is the UI update clock for least-recently-used eviction.
struct Cached {
    texture: Option<TextureHandle>,
    used: u64,
}

/// UI-owned bounded thumbnail cache and worker lifecycle. Stale results are
/// rejected by visibility, cancellation token and invalid source identity.
#[derive(Default)]
pub struct Store {
    worker: Option<Worker>,
    pending: Option<Job>,
    cache: HashMap<Key, Cached>,
    invalid: HashSet<Arc<Source>>,
    clock: u64,
    restart_at: Option<Instant>,
}

impl Drop for Store {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl Store {
    /// Cancel and reap the decoder before releasing the worker and textures.
    pub fn shutdown(&mut self) {
        if let Some(job) = self.pending.take() {
            job.cancel.store(true, Ordering::Relaxed);
        }
        if let Some(worker) = self.worker.take() {
            worker.join();
        }
    }

    /// Reap a disconnected worker and delay restart to avoid a tight loop.
    fn worker_lost(&mut self, ctx: &egui::Context) {
        self.shutdown();
        self.restart_at = Some(Instant::now() + RESTART_DELAY);
        ctx.request_repaint_after(RESTART_DELAY);
    }

    /// Distinguish a completed decoder failure from pending work.
    pub fn failed(&self, key: &Key) -> bool {
        self.invalid.contains(&key.source)
            || self.cache.get(key).is_some_and(|e| e.texture.is_none())
    }

    /// Returns an already uploaded texture without decoding synchronously.
    pub fn texture(&self, key: &Key) -> Option<&TextureHandle> {
        self.cache.get(key)?.texture.as_ref()
    }

    /// Reconciles the visible key set, worker events, cache and next job.
    /// Decoding can be suspended while preserving cached images for painting.
    pub fn update(
        &mut self,
        ctx: &egui::Context,
        visible: &[Key],
        enabled: bool,
        allow_decode: bool,
    ) {
        let allow_decode = enabled && allow_decode;
        self.clock += 1;
        if !enabled {
            self.cache.clear();
            self.invalid.clear();
        }
        if self.worker.is_none() && allow_decode && !visible.is_empty() {
            if let Some(delay) = self
                .restart_at
                .and_then(|at| at.checked_duration_since(Instant::now()))
            {
                ctx.request_repaint_after(delay);
                return;
            }
            self.worker = Worker::start(ctx.clone());
            if self.worker.is_none() {
                self.worker_lost(ctx);
                return;
            }
            self.restart_at = None;
        }
        let Some(worker) = &self.worker else { return };

        // Cancellation does not clear pending until its worker result arrives;
        // the next job cannot overtake an obsolete decode.
        if let Some(job) = &self.pending
            && (!allow_decode || !visible.contains(&job.key))
        {
            job.cancel.store(true, Ordering::Relaxed);
        }
        loop {
            let event = match worker.events.try_recv() {
                Ok(event) => event,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.worker_lost(ctx);
                    return;
                }
            };
            match event {
                // Invalidate all cached pictures for the observed identity,
                // including work that is already in flight.
                Event::Replaced(sources) => {
                    self.cache.retain(|key, _| !sources.contains(&key.source));
                    if let Some(job) = &self.pending
                        && sources.contains(&job.key.source)
                    {
                        job.cancel.store(true, Ordering::Relaxed);
                    }
                    self.invalid.extend(sources);
                }
                // A finished decode is not necessarily relevant to today's
                // visible tiles. Validate before allocating a UI texture.
                Event::Decoded(key, cancel, pixels) => {
                    self.pending = None;
                    if cancel.load(Ordering::Relaxed)
                        || !visible.contains(&key)
                        || self.invalid.contains(&key.source)
                    {
                        continue;
                    }
                    let texture = pixels.map(|bytes| {
                        ctx.load_texture(
                            "Timeline thumbnail",
                            ColorImage::from_rgb(SIZE, &bytes),
                            TextureOptions::LINEAR,
                        )
                    });
                    self.cache.insert(
                        key,
                        Cached {
                            texture,
                            used: self.clock,
                        },
                    );
                }
            }
        }

        // Touch visible keys before eviction so off-screen entries age first.
        for key in visible {
            if let Some(entry) = self.cache.get_mut(key) {
                entry.used = self.clock;
            }
        }
        if self.cache.len() > CACHE_LIMIT
            && let Some(oldest) = self
                .cache
                .iter()
                .min_by_key(|(_, entry)| entry.used)
                .map(|(key, _)| key.clone())
        {
            self.cache.remove(&oldest);
        }
        let mut watched = worker
            .watched
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Watch only identities represented in the visible set or bounded
        // cache. Drop invalidation records once no such key refers to them.
        let active_sources: HashSet<_> = visible
            .iter()
            .chain(self.cache.keys())
            .map(|key| key.source.clone())
            .collect();
        self.invalid
            .retain(|source| active_sources.contains(source));
        *watched = active_sources
            .into_iter()
            .filter(|source| !self.invalid.contains(source))
            .collect();
        drop(watched);

        if allow_decode
            && self.pending.is_none()
            && let Some(key) = visible
                .iter()
                .find(|key| !self.cache.contains_key(*key) && !self.invalid.contains(&key.source))
        {
            let cancel = Arc::new(AtomicBool::new(false));
            let job = Job {
                key: key.clone(),
                cancel,
            };
            match worker.jobs.try_send(job.clone()) {
                Ok(()) => self.pending = Some(job),
                Err(TrySendError::Disconnected(_)) => self.worker_lost(ctx),
                Err(TrySendError::Full(_)) => {}
            }
        }
    }
}

/// Decodes exactly one indexed source picture for preview only, checking
/// identity before and after the bounded subprocess. No export data changes.
fn decode(key: &Key, cancel: &AtomicBool) -> Result<Vec<u8>> {
    let source = &key.source;
    // FFmpeg's expression evaluator uses doubles; larger integer PTS
    // cannot be compared reliably by the exact select expression.
    if !source.identity.matches(&source.path) || key.pts.unsigned_abs() > (1 << 53) {
        return Err("Thumbnail source or timestamp is unavailable".into());
    }
    let mut command = Command::new(process::tool("ffmpeg"));
    command.args([
        "-nostdin",
        "-hide_banner",
        "-loglevel",
        "error",
        "-filter_threads",
        "1",
        "-copyts",
        "-protocol_whitelist",
        "file",
        "-f",
        process::media_format(&source.path)?,
    ]);
    let timestamp = source
        .base
        .checked_mul(Time::integer(key.pts))
        .ok_or("Unrepresentable thumbnail timestamp")?;
    if timestamp.seconds() > 0.001 {
        // Seek a little before the exact PTS, then match it in the original
        // stream time base. No FPS-derived frame numbers or approximate seeks.
        command.args([
            "-seek_timestamp",
            "1",
            "-ss",
            &format!("{:.6}", timestamp.seconds() - 0.001),
            "-noaccurate_seek",
        ]);
    }
    command.args(["-threads", "1", "-i", &process::local_input(&source.path)?,
        "-map", &format!("0:{}", source.stream), "-vf",
        &format!("select=eq(pts\\,{}),scale=w='max(1,trunc(min({width},{height}*dar)))':h='max(1,trunc(min({height},{width}/dar)))',format=rgb24,setsar=1,pad={width}:{height}:(ow-iw)/2:(oh-ih)/2",
            key.pts, width = SIZE[0], height = SIZE[1]),
        "-frames:v", "1", "-fps_mode", "passthrough", "-threads", "1", "-f", "rawvideo", "-"]);
    // Fixed RGB24 output size and timeout bound each job's resource use.
    let bytes = process::run(command, cancel, Duration::from_secs(5), RGB_BYTES as u64)?;
    if bytes.len() != RGB_BYTES || !source.identity.matches(&source.path) {
        return Err("Thumbnail frame is unavailable or the source changed".into());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (PathBuf, Media) {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/media/export-a.mp4");
        let media = spoolcut::media::inspect(&path, &AtomicBool::new(false)).unwrap();
        (path, media)
    }

    /// A linear decode is an independent oracle for seeking to both sides
    /// of a join in the generated VFR H.264 fixture with B pictures.
    #[test]
    #[ignore = "requires scripts/fixtures.py fixtures"]
    fn join_images_match_linear_vfr_decode() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/vfr-avc.mp4");
        let cancel = AtomicBool::new(false);
        let media = spoolcut::media::inspect(&path, &cancel).unwrap();
        let source = Source::new(&path, &media).unwrap();
        let mut command = Command::new(process::tool("ffmpeg"));
        command
            .args(["-v", "error", "-nostdin", "-filter_threads", "1", "-i"])
            .arg(&path)
            .args([
                "-vf",
                "scale=128:72,format=rgb24",
                "-fps_mode",
                "passthrough",
                "-threads",
                "1",
                "-f",
                "rawvideo",
                "-",
            ]);
        let rgb = process::run(
            command,
            &cancel,
            Duration::from_secs(30),
            (RGB_BYTES * 100) as u64,
        )
        .unwrap();
        assert_eq!(rgb.len(), media.frames.len() * RGB_BYTES);
        let join = media.boundaries[1];
        let split = media.frames.partition_point(|p| *p < join);
        for (start, end, last, index) in [
            (media.start, join, true, split - 1),
            (join, media.end, false, split),
        ] {
            let clip = Clip {
                id: 1,
                source: "fixture".into(),
                start,
                end,
            };
            let key = Key {
                source: source.clone(),
                pts: edge(&media, &clip, last).unwrap(),
            };
            let pixels = decode(&key, &cancel).unwrap();
            assert!(
                pixels == rgb[index * RGB_BYTES..(index + 1) * RGB_BYTES],
                "incorrect retained picture {index}"
            );
        }
    }

    #[test]
    fn sample_uses_presentation_time_within_the_trimmed_interval() {
        let (_, mut media) = fixture();
        media.frames = vec![-30, 4, 105, 110, 209, 310, 325];
        media.cfr = false;
        let clip = Clip {
            id: 1,
            source: "fixture".into(),
            start: 105,
            end: 325,
        };
        let span = Span {
            start: Time::ZERO,
            end: media.delta(clip.start, clip.end).unwrap(),
            speed: Time::ONE,
        };
        assert_eq!(edge(&media, &clip, false), Some(105));
        assert_eq!(edge(&media, &clip, true), Some(310));
        assert_eq!(sample(&media, &clip, span, 0, 3), Some(110));
        assert_eq!(sample(&media, &clip, span, 1, 3), Some(209));
        assert_eq!(sample(&media, &clip, span, 2, 3), Some(209));
        assert_eq!(sample(&media, &clip, span, 9, 10), Some(310));
        assert_eq!(sample(&media, &clip, span, 0, 0), None);
    }

    /// Six conformed periods put the three tile centers on pictures 1, 3
    /// and 5 of the trim. The first source PTS is 34 ticks after the cut,
    /// so proportional source time would still select picture 0.
    #[test]
    fn samples_conformed_cfr_on_a_quantized_clock() {
        let (_, mut media) = fixture();
        media.base = Time::new(1, 1000).unwrap();
        media.nominal = Time::new(30_000, 1001);
        media.audio = None;
        media.cfr = true;
        media.frames = vec![67, 100, 134, 167, 200, 234, 267, 300];
        media.end = 334;
        let clip = Clip {
            id: 1,
            source: "fixture".into(),
            start: 100,
            end: 300,
        };
        for rate in [Time::new(30_000, 1001).unwrap(), Time::integer(25)] {
            let start = Time::new(5, 7).unwrap();
            let span = Span {
                start,
                end: start
                    .checked_add(Time::integer(6).checked_div(rate).unwrap())
                    .unwrap(),
                speed: rate.checked_div(media.nominal.unwrap()).unwrap(),
            };
            assert_eq!(
                [0, 1, 2].map(|tile| sample(&media, &clip, span, tile, 3)),
                [Some(134), Some(200), Some(267)]
            );
        }
    }

    #[test]
    fn ffmpeg_decodes_exact_indexed_frames_and_rejects_replaced_sources() {
        let (path, _) = fixture();
        let dir = tempfile::tempdir().unwrap();
        let local = dir.path().join("Source ü.mp4");
        std::fs::copy(&path, &local).unwrap();
        let cancel = AtomicBool::new(false);
        let media = spoolcut::media::inspect(&local, &cancel).unwrap();
        let source = Source::new(&local, &media).unwrap();
        let key = |pts| Key {
            source: source.clone(),
            pts,
        };
        let first = decode(&key(0), &cancel).unwrap();
        let second = decode(&key(25_000), &cancel).unwrap();
        assert_eq!(first.len(), RGB_BYTES);
        assert_ne!(first, second);
        assert!(decode(&key(25_001), &cancel).is_err());
        std::fs::rename(&local, dir.path().join("old.mp4")).unwrap();
        std::fs::copy(&path, &local).unwrap();
        assert!(decode(&key(0), &cancel).is_err());
    }

    #[test]
    fn stale_results_are_discarded_and_cache_is_bounded() {
        let (path, media) = fixture();
        let source = Source::new(&path, &media).unwrap();
        let (jobs, requests) = mpsc::sync_channel(1);
        let (completed, events) = mpsc::channel();
        let watched = Arc::new(Mutex::new(HashSet::new()));
        let mut store = Store::default();
        store.worker = Some(Worker {
            jobs,
            events,
            watched,
            thread: std::thread::spawn(|| {}),
        });
        let ctx = egui::Context::default();
        let key = |pts| Key {
            source: source.clone(),
            pts,
        };
        store.update(&ctx, &[key(0)], true, true);
        let stale = requests.try_recv().unwrap();
        store.update(&ctx, &[key(1)], true, true);
        assert!(stale.cancel.load(Ordering::Relaxed));
        completed
            .send(Event::Decoded(
                stale.key,
                stale.cancel,
                Some(vec![0; RGB_BYTES]),
            ))
            .unwrap();
        store.update(&ctx, &[key(1)], true, true);
        assert!(!store.cache.contains_key(&key(0)));
        for pts in 1..=(CACHE_LIMIT as i64 + 3) {
            let job = requests.try_recv().unwrap();
            assert_eq!(job.key, key(pts));
            completed
                .send(Event::Decoded(
                    job.key,
                    job.cancel,
                    Some(vec![0; RGB_BYTES]),
                ))
                .unwrap();
            store.update(&ctx, &[key(pts)], true, true);
            assert!(store.texture(&key(pts)).is_some());
            assert!(store.cache.len() <= CACHE_LIMIT);
            store.update(&ctx, &[key(pts + 1)], true, true);
        }
        completed
            .send(Event::Replaced(vec![source.clone()]))
            .unwrap();
        store.update(&ctx, &[key(5)], true, true);
        assert!(store.cache.is_empty());
        assert!(store.invalid.contains(&source));
    }

    #[test]
    fn disconnected_worker_clears_pending_and_restarts_after_backoff() {
        let (path, media) = fixture();
        let key = Key {
            source: Source::new(&path, &media).unwrap(),
            pts: 0,
        };
        let (jobs, requests) = mpsc::sync_channel(1);
        let (completed, events) = mpsc::channel();
        let mut store = Store::default();
        store.worker = Some(Worker {
            jobs,
            events,
            watched: Arc::default(),
            thread: std::thread::spawn(|| {}),
        });
        let ctx = egui::Context::default();
        let visible = std::slice::from_ref(&key);
        store.update(&ctx, visible, true, true);
        let interrupted = requests.try_recv().unwrap();
        drop(completed);
        drop(requests);
        store.update(&ctx, visible, true, true);
        assert!(store.worker.is_none());
        assert!(store.pending.is_none());
        assert!(interrupted.cancel.load(Ordering::Relaxed));
        store.update(&ctx, visible, true, true);
        assert!(store.worker.is_none());

        // Advance past the retry deadline without sleeping.
        store.restart_at = Some(Instant::now() - RESTART_DELAY);
        store.update(&ctx, visible, true, true);
        let event = store
            .worker
            .as_ref()
            .unwrap()
            .events
            .recv_timeout(Duration::from_secs(15))
            .unwrap();
        assert!(matches!(event, Event::Decoded(decoded, _, Some(_)) if decoded == key));
    }

    /// Test subprocess for the shutdown handshake. The file lock belongs to
    /// the child alone and is released by the OS when the child exits.
    #[test]
    fn stalled_decoder_child() {
        let Some(dir) = std::env::var_os("SPOOLCUT_TEST_STALLED_DECODER_DIR") else {
            return;
        };
        let dir = PathBuf::from(dir);
        let lock = std::fs::File::create(dir.join("running")).unwrap();
        lock.lock().unwrap();
        std::fs::write(dir.join("ready"), []).unwrap();
        std::thread::sleep(Duration::from_secs(30));
        drop(lock);
    }

    #[test]
    fn shutdown_cancels_and_joins_an_active_decoder() {
        let (path, media) = fixture();
        let key = Key {
            source: Source::new(&path, &media).unwrap(),
            pts: 0,
        };
        let dir = tempfile::tempdir().unwrap();
        let child_dir = dir.path().to_owned();
        let ctx = egui::Context::default();
        let (finished, result) = mpsc::channel();
        let worker = Worker::spawn(ctx.clone(), move |_, cancel| {
            let mut command = Command::new(std::env::current_exe().unwrap());
            command.args(["--exact", "thumbnails::tests::stalled_decoder_child"]);
            command.env("SPOOLCUT_TEST_STALLED_DECODER_DIR", &child_dir);
            let output = process::run(command, cancel, Duration::from_secs(20), RGB_BYTES as u64);
            finished.send(output.clone()).unwrap();
            output
        })
        .unwrap();
        let mut store = Store::default();
        store.worker = Some(worker);
        store.update(&ctx, &[key], true, true);
        let deadline = Instant::now() + Duration::from_secs(10);
        while !dir.path().join("ready").exists() {
            assert!(Instant::now() < deadline, "decoder never started");
            std::thread::sleep(Duration::from_millis(10));
        }
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(dir.path().join("running"))
            .unwrap();
        assert!(lock.try_lock().is_err());
        store.shutdown();
        assert_eq!(
            result.try_recv().unwrap().unwrap_err(),
            "Operation cancelled"
        );
        lock.try_lock().unwrap();
        assert!(store.worker.is_none());
        assert!(store.pending.is_none());
    }

    /// Run a real worker in a subprocess so the parent can reap it even
    /// if opening the FIFO regresses to an uninterruptible worker join.
    #[cfg(unix)]
    #[test]
    fn fifo_replacement_worker_child() {
        let Some(dir) = std::env::var_os("SPOOLCUT_TEST_FIFO_DIR") else {
            return;
        };
        let dir = PathBuf::from(dir);
        let (fixture, _) = fixture();
        let path = dir.join("source.mp4");
        std::fs::copy(fixture, &path).unwrap();
        let media = spoolcut::media::inspect(&path, &AtomicBool::new(false)).unwrap();
        let key = Key {
            source: Source::new(&path, &media).unwrap(),
            pts: 0,
        };
        let (entered, ready) = mpsc::channel();
        let (release, go) = mpsc::channel();
        let (decoded, result) = mpsc::channel();
        let ctx = egui::Context::default();
        let worker = Worker::spawn(ctx.clone(), move |key, cancel| {
            entered.send(()).unwrap();
            go.recv_timeout(Duration::from_secs(5)).unwrap();
            let outcome = decode(key, cancel);
            decoded.send(outcome.clone()).unwrap();
            outcome
        })
        .unwrap();
        let mut store = Store::default();
        store.worker = Some(worker);
        store.update(&ctx, &[key], true, true);
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        std::fs::rename(&path, dir.join("original.mp4")).unwrap();
        let fifo = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
        // SAFETY: fifo is a live, NUL-terminated path in the private test directory.
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        release.send(()).unwrap();
        store.shutdown();
        let error = result.try_recv().unwrap().unwrap_err();
        assert_eq!(error, "Thumbnail source or timestamp is unavailable");
        assert!(store.worker.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn shutdown_joins_worker_after_fifo_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let mut command = Command::new(std::env::current_exe().unwrap());
        command.args([
            "--exact",
            "thumbnails::tests::fifo_replacement_worker_child",
        ]);
        command.env("SPOOLCUT_TEST_FIFO_DIR", dir.path());
        process::run(
            command,
            &AtomicBool::new(false),
            Duration::from_secs(15),
            8192,
        )
        .unwrap();
    }
}
