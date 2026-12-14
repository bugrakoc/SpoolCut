//! Preview-only peak envelopes shared by the playback meter and timeline.
//! One cancellable decode at a time, with no backlog after seeks or relinks.
use eframe::egui;
use spoolcut::{
    edit::Source,
    media::Media,
    process::{self, Result},
};
use std::{
    collections::VecDeque,
    path::PathBuf,
    process::Command,
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

const SECONDS: i64 = 30;
const BUCKETS: i64 = 100;
const LIMIT: usize = 64;
type Peak = [f32; 2];

struct Tile {
    media: Weak<Media>,
    start: i64,
    peaks: Vec<Peak>,
    last_frame: u64,
}

#[derive(Default)]
pub struct Store {
    tiles: VecDeque<Tile>,
    job: Option<thread::JoinHandle<Tile>>,
    cancel: Arc<AtomicBool>,
}

/// Decode on the absolute source clock. first_pts aligns leading silence
/// and removes preroll before the requested tile, including AAC priming.
fn decode(path: PathBuf, media: &Media, start: i64, cancel: &AtomicBool) -> Result<Vec<Peak>> {
    media.check_source(&path)?;
    let channels = media.audio_channels().ok_or("Missing audio")?.min(2);
    let mut command = Command::new(process::tool("ffmpeg"));
    command.args([
        "-v",
        "error",
        "-nostdin",
        "-copyts",
        "-threads",
        "1",
        "-protocol_whitelist",
        "file",
        "-f",
        process::media_format(&path)?,
    ]);
    if start > 0 {
        command.args(["-seek_timestamp", "1", "-ss", &(start - 1).to_string()]);
    }
    let first = start.checked_mul(48000).ok_or("Peak clock overflow")?;
    command.args([
        "-i",
        &process::local_input(&path)?,
        "-map",
        "0:a:0",
        "-af",
        &format!(
            "aresample=48000:first_pts={first},atrim=end_sample={},asetpts=PTS-STARTPTS",
            SECONDS * 48000
        ),
        "-ac",
        &channels.to_string(),
        "-f",
        "f32le",
        "-",
    ]);
    let bytes = process::run(
        command,
        cancel,
        Duration::from_secs(25),
        SECONDS as u64 * 48000 * 8,
    )?;
    media.check_source(&path)?;
    Ok(peaks(&bytes, channels))
}

fn peaks(bytes: &[u8], channels: usize) -> Vec<Peak> {
    bytes
        .chunks(480 * channels * 4)
        .map(|bucket| {
            let mut peak = [0f32; 2];
            for (i, sample) in bucket.as_chunks::<4>().0.iter().enumerate() {
                let value = f32::from_le_bytes(*sample).abs();
                peak[i % channels] = peak[i % channels].max(value.min(1.));
            }
            peak
        })
        .collect()
}

impl Store {
    pub fn shutdown(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(job) = self.job.take() {
            let _ = job.join();
        }
    }

    /// Arc identity belongs to one inspection. A newly relinked source
    /// cannot hit an earlier tile, even at the same filesystem path.
    pub fn peak(&mut self, ctx: &egui::Context, source: &Source, seconds: f64) -> Option<Peak> {
        self.range(ctx, source, seconds, seconds)
    }

    /// Combine every 10 ms bucket touched by a pixel, including across
    /// decode tiles. Point queries (the meter) read exactly one bucket.
    pub fn range(
        &mut self,
        ctx: &egui::Context,
        source: &Source,
        from: f64,
        to: f64,
    ) -> Option<Peak> {
        let first = (from * BUCKETS as f64).floor() as i64;
        let end = ((to * BUCKETS as f64).ceil() as i64).max(first.saturating_add(1));
        let mut bucket = first;
        let mut result = None;
        // No more than the whole cache can contribute to one column.
        for _ in 0..LIMIT {
            let next = end.min(
                bucket.saturating_add(SECONDS * BUCKETS - bucket.rem_euclid(SECONDS * BUCKETS)),
            );
            if let Some(tile) = self.tile(ctx, source, bucket) {
                let offset = bucket.rem_euclid(SECONDS * BUCKETS) as usize;
                for peak in tile
                    .peaks
                    .iter()
                    .skip(offset)
                    .take((next - bucket) as usize)
                {
                    let max = result.get_or_insert([0f32; 2]);
                    for channel in 0..2 {
                        max[channel] = max[channel].max(peak[channel]);
                    }
                }
            }
            if next >= end {
                break;
            }
            bucket = next;
        }
        result
    }

    /// Share one bounded asynchronous cache across all views and instances.
    fn tile(&mut self, ctx: &egui::Context, source: &Source, bucket: i64) -> Option<&Tile> {
        let frame = ctx.cumulative_frame_nr();
        if self.job.as_ref().is_some_and(|job| job.is_finished())
            && let Ok(tile) = self.job.take()?.join()
        {
            if self.tiles.len() >= LIMIT {
                let (oldest, _) = self
                    .tiles
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, t)| t.last_frame)?;
                self.tiles.remove(oldest);
            }
            self.tiles.push_back(tile);
        }
        let media = source.media.as_ref()?;
        if source.changed() || source.missing() || media.audio_channels().is_none() {
            return None;
        }
        let start = bucket.div_euclid(BUCKETS * SECONDS) * SECONDS;
        if let Some(index) = self
            .tiles
            .iter()
            .rposition(|t| t.start == start && t.media.as_ptr() == Arc::as_ptr(media))
        {
            self.tiles[index].last_frame = frame;
            return self.tiles.get(index);
        }
        // A zoomed-out view can span more tiles than the entire cache.
        // Do not continuously regenerate visible tiles to evict one another.
        if self.tiles.len() >= LIMIT && self.tiles.iter().all(|tile| tile.last_frame == frame) {
            return None;
        }
        if self.job.is_none() {
            let cancel = self.cancel.clone();
            let media = media.clone();
            let path = source.path.clone();
            self.job = thread::Builder::new()
                .name("audio peaks".into())
                .spawn(move || {
                    let peaks = decode(path, &media, start, &cancel).unwrap_or_default();
                    Tile {
                        media: Arc::downgrade(&media),
                        start,
                        peaks,
                        last_frame: frame,
                    }
                })
                .ok();
        }
        ctx.request_repaint_after(Duration::from_millis(80));
        None
    }

    /// Input peaks at the preview playhead, independent of monitor gain.
    pub fn meter(&mut self, ui: &mut egui::Ui, s: &crate::session::Session) {
        let Some((source, time)) = s.audio_position() else {
            return;
        };
        let Some(channels) = source.media.as_ref().and_then(|m| m.audio_channels()) else {
            return;
        };
        let peak = self.peak(ui.ctx(), source, time);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.;
            for i in 0..channels.min(2) {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(88., 10.), egui::Sense::hover());
                ui.painter().text(
                    rect.left_center(),
                    egui::Align2::LEFT_CENTER,
                    if channels == 1 { "M" } else { ["L", "R"][i] },
                    egui::FontId::monospace(10.),
                    ui.visuals().text_color(),
                );
                let mut bar = rect;
                bar.min.x += 12.;
                ui.painter()
                    .rect_filled(bar, 1., ui.visuals().extreme_bg_color);
                if let Some(levels) = peak.filter(|_| s.playing) {
                    let db = 20. * levels[i].max(0.001).log10();
                    bar.max.x = bar.left() + bar.width() * (1. + db / 60.);
                    ui.painter().rect_filled(
                        bar,
                        1.,
                        if db > -1. {
                            egui::Color32::RED
                        } else {
                            egui::Color32::LIGHT_GREEN
                        },
                    );
                }
            }
        })
        .response
        .on_hover_text("Source peaks · −60 to 0 dBFS");
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        self.shutdown()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stereo_peaks_keep_channels_and_partial_tail() {
        let mut data = vec![0f32; 962];
        data[0] = -0.5;
        data[959] = 0.8;
        data[960] = 0.3;
        let bytes: Vec<_> = data.into_iter().flat_map(f32::to_le_bytes).collect();
        assert_eq!(peaks(&bytes, 2), [[0.5, 0.8], [0.3, 0.]]);
    }
}
