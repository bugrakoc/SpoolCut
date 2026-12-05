//! Visible thumbnails from the inspected presentation index and one low-cost
//! FFmpeg worker. Project edits and the libmpv preview own no thumbnail state.

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use spoolcut::{
    edit::Clip,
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
        mpsc::{self, Receiver, SyncSender},
    },
    time::{Duration, Instant},
};

const SIZE: [usize; 2] = [128, 72];
const RGB_BYTES: usize = SIZE[0] * SIZE[1] * 3;
const CACHE_LIMIT: usize = 96;
const WATCH_INTERVAL: Duration = Duration::from_secs(2);
pub const VISIBLE_LIMIT: usize = 48;
pub const TILE_WIDTH: f64 = 84.0;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Source {
    path: PathBuf,
    identity: SourceIdentity,
    stream: usize,
    base: Time,
}

impl Source {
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

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub source: Arc<Source>,
    pub pts: i64,
}

// Each tile samples the picture presented at its center. Scaling the selected
// source interval and its timeline span by the same fraction also covers retiming.
pub fn sample(media: &Media, clip: &Clip, tile: usize, count: usize) -> Option<i64> {
    if tile >= count {
        return None;
    }
    let start = i128::from(clip.start);
    let length = i128::from(clip.end) - start;
    let target = clip
        .start
        .checked_add(i64::try_from(length * (2 * tile as i128 + 1) / (2 * count as i128)).ok()?)?;
    let index = media
        .frames
        .partition_point(|&pts| pts <= target)
        .checked_sub(1)?;
    let pts = media.frames[index];
    (clip.start <= pts && pts < clip.end).then_some(pts)
}

struct Job {
    key: Key,
    cancel: Arc<AtomicBool>,
}

enum Event {
    Decoded(Key, Arc<AtomicBool>, Option<Vec<u8>>),
    Replaced(Vec<Arc<Source>>),
}

struct Worker {
    jobs: SyncSender<Job>,
    events: Receiver<Event>,
    watched: Arc<Mutex<HashSet<Arc<Source>>>>,
}

impl Worker {
    fn start(ctx: egui::Context) -> Option<Self> {
        let (jobs, receive) = mpsc::sync_channel::<Job>(1);
        let (send, events) = mpsc::channel();
        let watched = Arc::new(Mutex::new(HashSet::<Arc<Source>>::new()));
        let watch = watched.clone();
        std::thread::Builder::new()
            .name("timeline-thumbnails".into())
            .spawn(move || {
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
        })
    }
}

struct Cached {
    texture: Option<TextureHandle>,
    used: u64,
}

#[derive(Default)]
pub struct Store {
    worker: Option<Worker>,
    pending: Option<Job>,
    cache: HashMap<Key, Cached>,
    invalid: HashSet<Arc<Source>>,
    clock: u64,
}

impl Drop for Store {
    fn drop(&mut self) {
        if let Some(job) = &self.pending {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }
}

impl Store {
    pub fn texture(&self, key: &Key) -> Option<&TextureHandle> {
        self.cache.get(key)?.texture.as_ref()
    }

    pub fn update(
        &mut self,
        ctx: &egui::Context,
        visible: &[Key],
        enabled: bool,
        allow_decode: bool,
    ) {
        self.clock += 1;
        if !enabled {
            self.cache.clear();
            self.invalid.clear();
        }
        if self.worker.is_none() && allow_decode && !visible.is_empty() {
            self.worker = Worker::start(ctx.clone());
        }
        let Some(worker) = &self.worker else { return };

        if let Some(job) = &self.pending
            && (!allow_decode || !visible.contains(&job.key))
        {
            job.cancel.store(true, Ordering::Relaxed);
        }
        for event in worker.events.try_iter() {
            match event {
                Event::Replaced(sources) => {
                    self.cache.retain(|key, _| !sources.contains(&key.source));
                    if let Some(job) = &self.pending
                        && sources.contains(&job.key.source)
                    {
                        job.cancel.store(true, Ordering::Relaxed);
                    }
                    self.invalid.extend(sources);
                }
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
        let mut watched = worker.watched.lock().unwrap();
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
            if worker
                .jobs
                .try_send(Job {
                    key: key.clone(),
                    cancel: cancel.clone(),
                })
                .is_ok()
            {
                self.pending = Some(Job {
                    key: key.clone(),
                    cancel,
                });
            }
        }
    }
}

fn decode(key: &Key, cancel: &AtomicBool) -> Result<Vec<u8>> {
    let source = &key.source;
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
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/media/export-a.mp4");
        let media = spoolcut::media::inspect(&path, &AtomicBool::new(false)).unwrap();
        (path, media)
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
        assert_eq!(sample(&media, &clip, 0, 3), Some(110));
        assert_eq!(sample(&media, &clip, 1, 3), Some(209));
        assert_eq!(sample(&media, &clip, 2, 3), Some(209));
        assert_eq!(sample(&media, &clip, 9, 10), Some(310));
        assert_eq!(sample(&media, &clip, 0, 0), None);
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
}
