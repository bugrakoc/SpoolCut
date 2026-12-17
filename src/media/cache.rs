//! Disposable GUI inspection records. Export and replacement probes bypass this store.
use super::*;
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::PathBuf};

const LIMIT: u64 = 16 << 20;
const CAPACITY: u64 = 256 << 20;

/// One backend fingerprint per inspection batch. Any cache I/O failure is a miss.
pub struct InspectionCache(Option<(PathBuf, Sha256)>);

impl InspectionCache {
    /// Separate incompatible schemas, app releases and actual multimedia builds.
    pub fn new(cancel: &AtomicBool) -> Self {
        let setup = || {
            let root = if cfg!(windows) {
                std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
            } else {
                std::env::var_os("XDG_CACHE_HOME")
                    .map(PathBuf::from)
                    .or_else(|| std::env::home_dir().map(|p| p.join(".cache")))
            }?;
            if !root.is_absolute() {
                return None;
            }
            let mut hash = Sha256::new();
            hash.update(concat!("inspection-1/", env!("CARGO_PKG_VERSION")));
            for tool in ["ffmpeg", "ffprobe"] {
                let mut cmd = Command::new(process::tool(tool));
                cmd.arg("-version");
                hash.update(process::run(cmd, cancel, Duration::from_secs(5), 131072).ok()?);
            }
            Some((root.join("spoolcut/inspection"), hash))
        };
        Self(setup())
    }

    /// Hash the opened file as well as its metadata so same-size rewrites with
    /// restored timestamps cannot reuse a previous packet index.
    pub fn inspect(&self, path: &Path, cancel: &AtomicBool) -> Result<Media> {
        check_cancel(cancel)?;
        let Some((root, seed)) = &self.0 else {
            return inspect(path, cancel);
        };
        let mut file = open_source(path).map_err(|e| e.to_string())?;
        let identity = SourceIdentity::read(&file)?;
        let mut hash = seed.clone();
        hash.update(path.as_os_str().as_encoded_bytes());
        hash.update(serde_json::to_vec(&identity).unwrap_or_default());
        let mut buf = [0; 65536];
        loop {
            check_cancel(cancel)?;
            let n = file.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
        }
        let key = hash.finalize();
        let name: String = key.iter().map(|b| format!("{b:02x}")).collect();
        let target = root.join(format!("{name}.idx"));
        if let Some(media) = load(&target, &key)
            && media.identity.as_ref() == Some(&identity)
            && identity.matches(path)
        {
            return Ok(media);
        }
        let media = inspect(path, cancel)?;
        if media.details.is_some()
            && media.identity.as_ref() == Some(&identity)
            && let Ok(data) = serde_json::to_vec(&media)
        {
            let _ = store(root, &target, &key, &data);
        }
        Ok(media)
    }
}

/// Bind the checksum to the expected key to reject swapped or truncated files.
fn load(path: &Path, key: &[u8]) -> Option<Media> {
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > LIMIT {
        return None;
    }
    let (checksum, data) = bytes.split_at_checked(32)?;
    if checksum
        != &Sha256::new()
            .chain_update(key)
            .chain_update(data)
            .finalize()[..]
    {
        return None;
    }
    serde_json::from_slice(data).ok()
}

/// Serialize eviction and publication across processes without waiting on a
/// competing writer. Evict oldest completed entries before atomic rename.
fn store(root: &Path, target: &Path, key: &[u8], data: &[u8]) -> std::io::Result<()> {
    let mut size = data.len() as u64 + 32;
    if size > LIMIT {
        return Ok(());
    }
    fs::create_dir_all(root)?;
    let lock = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("lock"))?;
    if lock.try_lock().is_err() {
        return Ok(());
    }
    let mut entries = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path();
        if !entry.file_type()?.is_file()
            || !path.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                n.len() == 68
                    && n.ends_with(".idx")
                    && n.as_bytes()[..64].iter().all(u8::is_ascii_hexdigit)
            })
        {
            continue;
        }
        let m = entry.metadata()?;
        size = size.saturating_add(m.len());
        entries.push((m.modified()?, path, m.len()));
    }
    entries.sort_unstable();
    let count = entries.len();
    for (i, (_, path, len)) in entries.into_iter().enumerate() {
        if size <= CAPACITY && count - i < 512 {
            break;
        }
        fs::remove_file(path)?;
        size -= len;
    }
    let mut tmp = tempfile::NamedTempFile::new_in(root)?;
    tmp.write_all(
        &Sha256::new()
            .chain_update(key)
            .chain_update(data)
            .finalize(),
    )?;
    tmp.write_all(data)?;
    tmp.as_file().sync_all()?;
    tmp.persist(target)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Confirm a genuine hit (unchanged record), checksum recovery, backend
    /// segregation and detection of edits hidden by restored timestamps.
    #[test]
    fn inspection_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("İstanbul.mp4");
        fs::copy("tests/media/export-a.mp4", &path).unwrap();
        let root = dir.path().join("cache");
        let cache = InspectionCache(Some((root.clone(), Sha256::new())));
        let cancel = AtomicBool::new(false);
        let first = cache.inspect(&path, &cancel).unwrap();
        let entries = || {
            fs::read_dir(&root)
                .unwrap()
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "idx"))
                .collect::<Vec<_>>()
        };
        let record = entries().pop().unwrap();
        let identity = SourceIdentity::read(&File::open(&record).unwrap()).unwrap();
        let hit = cache.inspect(&path, &cancel).unwrap();
        assert!(identity.matches(&record));
        assert_eq!(first.frames, hit.frames);
        super::super::compatible(&first, &hit).unwrap();
        fs::write(&record, b"truncated").unwrap();
        assert_eq!(
            cache.inspect(&path, &cancel).unwrap().boundaries,
            first.boundaries
        );
        assert!(record.metadata().unwrap().len() > 32);
        let other = InspectionCache(Some((
            root.clone(),
            Sha256::new().chain_update(b"new backend"),
        )));
        other.inspect(&path, &cancel).unwrap();
        assert_eq!(entries().len(), 2);
        let meta = path.metadata().unwrap();
        let mut f = File::create(&path).unwrap();
        f.set_len(meta.len()).unwrap();
        f.write_all(b"broken").unwrap();
        f.set_modified(meta.modified().unwrap()).unwrap();
        drop(f);
        assert!(cache.inspect(&path, &cancel).is_err());
    }

    #[test]
    fn eviction_preserves_unrelated_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let keep = root.join("other.idx");
        fs::write(&keep, b"keep").unwrap();
        for n in 0..512 {
            fs::write(root.join(format!("{n:064x}.idx")), []).unwrap();
        }
        store(
            root,
            &root.join(format!("{:064x}.idx", 512)),
            b"key",
            b"data",
        )
        .unwrap();
        assert_eq!(fs::read_dir(root).unwrap().count(), 514);
        assert!(keep.exists());
    }
}
