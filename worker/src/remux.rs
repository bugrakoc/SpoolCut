//! Safe single-owner interface to the worker's libavformat adapter.
//! Native contexts never cross the process boundary or outlive the job.
use super::CANCEL;
use spoolcut::{
    export::{Metadata, VideoWriter},
    process::{self, Result},
    timing::Time,
};
use std::{
    ffi::{CStr, CString, c_char, c_int, c_void},
    path::Path,
    ptr::{self, NonNull},
    sync::atomic::Ordering,
};

unsafe extern "C" {
    fn sc_create(
        out: *mut *mut c_void,
        path: *const c_char,
        muxer: *const c_char,
        num: c_int,
        den: c_int,
        interrupt: extern "C" fn(*mut c_void) -> c_int,
    ) -> c_int;
    fn sc_configuration(r: *mut c_void, record: *const u8, size: c_int) -> c_int;
    fn sc_chapter(r: *mut c_void, start: i64, end: i64, title: *const c_char) -> c_int;
    fn sc_tag(r: *mut c_void, key: *const c_char, value: *const c_char) -> c_int;
    fn sc_select(
        r: *mut c_void,
        path: *const c_char,
        format: *const c_char,
        stream: c_int,
        skip: usize,
        audio: c_int,
        delayed: c_int,
    ) -> c_int;
    fn sc_pcm(r: *mut c_void, rate: c_int, channels: c_int) -> c_int;
    fn sc_audio(r: *mut c_void, pts: i64, data: *const u8, size: c_int) -> c_int;
    fn sc_packet(r: *mut c_void, pts: i64, dts: i64, duration: i64) -> c_int;
    fn sc_finish(r: *mut c_void) -> c_int;
    fn sc_free(r: *mut c_void);
    fn av_strerror(code: c_int, buffer: *mut c_char, size: usize) -> c_int;
}

/// No Rust context pointer is retained. The cancellation flag is static
/// because each process handles exactly one request.
extern "C" fn interrupted(_: *mut c_void) -> c_int {
    CANCEL.load(Ordering::Relaxed).into()
}

fn check(operation: &str, code: c_int) -> Result<()> {
    if code >= 0 {
        return Ok(());
    }
    let mut buffer = [0; 128];
    // SAFETY: FFmpeg writes a terminated message within the supplied length.
    let reason = unsafe {
        av_strerror(code, buffer.as_mut_ptr(), buffer.len());
        CStr::from_ptr(buffer.as_ptr()).to_string_lossy()
    };
    Err(format!("Direct remux {operation}: {reason} ({code})"))
}

fn string(value: &str) -> Result<CString> {
    CString::new(value).map_err(|_| "Unexpected NUL in remux argument".into())
}

/// Preserve verbatim drive paths
/// and pass only absolute local filesystem names to the file protocol.
fn path_string(path: &Path) -> Result<CString> {
    if !path.is_absolute() {
        return Err("Expected absolute remux path".into());
    }
    string(path.to_str().ok_or("Invalid UTF-8 remux path")?)
}

/// Owns even a partially initialized context. A failed selection invalidates
/// packet writes until another input has been opened successfully.
pub(super) struct Writer {
    handle: NonNull<c_void>,
    selected: bool,
}

impl Drop for Writer {
    fn drop(&mut self) {
        // SAFETY: uniquely owned allocation from sc_create, freed once.
        unsafe { sc_free(self.handle.as_ptr()) }
    }
}

impl VideoWriter for Writer {
    fn create(output: &Path, muxer: &str, rate: Time, metadata: &Metadata) -> Result<Self> {
        let path = path_string(output)?;
        let format = string(muxer)?;
        let (num, den) = rate.parts();
        let num = num.try_into().map_err(|_| "Video rate overflow")?;
        let den = den.try_into().map_err(|_| "Video rate overflow")?;
        let mut raw = ptr::null_mut();
        // SAFETY: writable out pointer, valid strings through the call and
        // a process-lifetime callback. Adopt partial allocations before '?'.
        let status = unsafe {
            sc_create(
                &mut raw,
                path.as_ptr(),
                format.as_ptr(),
                num,
                den,
                interrupted,
            )
        };
        let writer = Self {
            handle: NonNull::new(raw).ok_or("Cannot allocate remux context")?,
            selected: false,
        };
        check("opening output", status)?;
        for (key, value) in [
            (c"title", &metadata.title),
            (c"artist", &metadata.author),
            (c"comment", &metadata.description),
        ] {
            if !value.is_empty() {
                let value = string(value)?;
                // SAFETY: the dictionary copies both strings before returning.
                check("setting metadata", unsafe {
                    sc_tag(raw, key.as_ptr(), value.as_ptr())
                })?;
            }
        }
        Ok(writer)
    }

    fn configuration(&mut self, record: &[u8]) -> Result<()> {
        let size = record
            .len()
            .try_into()
            .map_err(|_| "Video configuration overflow")?;
        // SAFETY: the adapter copies exactly size bytes during this borrow.
        check("setting decoder configuration", unsafe {
            sc_configuration(self.handle.as_ptr(), record.as_ptr(), size)
        })
    }

    fn chapter(&mut self, start: i64, end: i64, title: &str) -> Result<()> {
        let title = string(title)?;
        // SAFETY: the output owns the chapter and copies the terminated title.
        check("setting chapter", unsafe {
            sc_chapter(self.handle.as_ptr(), start, end, title.as_ptr())
        })
    }

    fn pcm(&mut self, rate: i64, channels: usize) -> Result<()> {
        let rate = rate.try_into().map_err(|_| "PCM rate overflow")?;
        let channels = channels.try_into().map_err(|_| "PCM channel overflow")?;
        // SAFETY: exclusive context, scalar arguments checked by the adapter.
        check("configuring PCM", unsafe {
            sc_pcm(self.handle.as_ptr(), rate, channels)
        })
    }

    fn audio(&mut self, pts: i64, pcm: Option<&[u8]>) -> Result<()> {
        if !self.selected {
            return Err("Missing remux input".into());
        }
        let data = pcm.map_or(ptr::null(), |p| p.as_ptr());
        let size = pcm
            .map_or(0, |p| p.len())
            .try_into()
            .map_err(|_| "PCM packet overflow")?;
        // SAFETY: a non-null slice is copied before returning. Null requests
        // AAC from the adapter's own checked input cursor.
        check("writing audio", unsafe {
            sc_audio(self.handle.as_ptr(), pts, data, size)
        })
    }

    fn select(
        &mut self,
        source: &Path,
        stream: usize,
        skip: usize,
        aac_delayed: Option<bool>,
    ) -> Result<()> {
        self.selected = false;
        let path = path_string(&std::path::absolute(source).map_err(|e| e.to_string())?)?;
        let format = string(process::media_format(source)?)?;
        let stream = stream.try_into().map_err(|_| "Stream index overflow")?;
        // SAFETY: exclusive live context, strings borrowed for this call
        // only. The adapter bounds-checks the stream before dereferencing.
        check("selecting input", unsafe {
            sc_select(
                self.handle.as_ptr(),
                path.as_ptr(),
                format.as_ptr(),
                stream,
                skip,
                aac_delayed.is_some().into(),
                aac_delayed.unwrap_or_default().into(),
            )
        })?;
        self.selected = aac_delayed.is_none();
        Ok(())
    }

    fn packet(&mut self, pts: i64, dts: i64, duration: i64) -> Result<()> {
        if !self.selected {
            return Err("Missing remux input".into());
        }
        // SAFETY: successful selection initialized input and output stream.
        check("copying picture", unsafe {
            sc_packet(self.handle.as_ptr(), pts, dts, duration)
        })
    }

    fn finish(self) -> Result<()> {
        if !self.selected {
            return Err("Missing remux input".into());
        }
        // SAFETY: header written, consuming self prevents a second trailer.
        // The adapter clears the closed IO pointer before Drop runs.
        check("closing output", unsafe { sc_finish(self.handle.as_ptr()) })
    }
}
