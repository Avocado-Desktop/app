//! Songs and videos on the disk, so that they are downloaded once. A file is named after what is in it, and only the cache of a profile knows
//! which song that is.
use std::{
    collections::HashSet,
    fs, io,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError, Weak,
        atomic::{AtomicU64, Ordering::SeqCst},
    },
    time::{Duration, SystemTime},
};

use avocado_innertube::server::{File, Video};
use bytes::Bytes;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::{task::spawn_blocking, time::sleep};

use crate::store::Store;

const MEGABYTE: u64 = 1_000_000;
const PART: usize = 256 * 1024;
/// A file that is still being written has a name with a dot. After this long, it was left behind.
const UNFINISHED: Duration = Duration::from_secs(60 * 60);
const LOOK_AGAIN: Duration = Duration::from_secs(1);

/// What is remembered of a song whose file is on the disk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    hash: String,
    len: u64,
    mime_type: String,
    pub player_response: Value,
    /// Its length, width and height.
    video: Option<(u64, u32, u32)>,
}
impl Entry {
    pub fn video(&self) -> Option<Video> {
        self.video.map(|(len, width, height)| Video { len, width, height })
    }
}
pub struct Kept {
    pub entry: Entry,
    file: Mutex<fs::File>,
}
impl File for Kept {
    fn len(&self) -> u64 {
        self.entry.len
    }
    fn mime_type(&self) -> &str {
        &self.entry.mime_type
    }
    fn read(&self, at: u64, count: usize) -> io::Result<Bytes> {
        let count = self.entry.len.saturating_sub(at).min(count.min(PART) as u64);
        read_at(&self.file, at, count as usize)
    }
}
/// All of it, or an error.
pub fn read_at(file: &Mutex<fs::File>, at: u64, count: usize) -> io::Result<Bytes> {
    let mut bytes = vec![0; count];
    let mut file = file.lock().unwrap_or_else(PoisonError::into_inner);
    file.seek(SeekFrom::Start(at))?;
    file.read_exact(&mut bytes)?;
    Ok(bytes.into())
}

/// The files, whoever listens.
pub struct CacheFiles {
    folder: PathBuf,
    max: AtomicU64,
}
/// What an open profile has of them.
pub struct SongShelf {
    files: Arc<CacheFiles>,
    /// Those that are being put there.
    coming: Mutex<HashSet<String>>,
}
impl SongShelf {
    pub fn new(files: Arc<CacheFiles>) -> Self {
        Self { files, coming: Mutex::default() }
    }
    /// Looks on the disk.
    pub fn get(&self, store: &Store, id: &str, lasts: Duration) -> Option<Kept> {
        let entry = store.kept_song(id, lasts)?;
        let opened = fs::File::open(path(&self.files.folder, &entry.hash)).ok();
        let Some(file) = opened.filter(|file| file.metadata().is_ok_and(|it| it.len() == entry.len)) else {
            store.forget_song(id);
            return None;
        };
        // Those that weren't used for the longest time go first. If this fails, it only goes too early
        let _ = file.set_modified(SystemTime::now());
        Some(Kept { entry, file: Mutex::new(file) })
    }
    /// Once all of it is there. `player_response` and `video` are what was said about it.
    pub fn keep(self: &Arc<Self>, store: Weak<Store>, id: String, file: Arc<dyn File>, player_response: Value, video: Option<Video>) {
        if file.is_whole() == Some(false) || !self.files.may_keep(file.len()) || !self.coming().insert(id.clone()) {
            return;
        }
        let this = self.clone();
        tokio::spawn(async move {
            // It must not hold on to a video that nobody watches to its end
            let (waiting, mut now) = (Arc::downgrade(&file), Some(file));
            let file = loop {
                match now.take().or_else(|| waiting.upgrade()).filter(|_| store.strong_count() > 0) {
                    Some(file) if file.is_whole().is_some() => break file,
                    Some(_) => {}
                    None => {
                        this.coming().remove(&id);
                        return;
                    }
                }
                sleep(LOOK_AGAIN).await;
            };
            let (shelf, key) = (this.clone(), id.clone());
            let kept = spawn_blocking(move || {
                let Some(store) = store.upgrade().filter(|_| file.is_whole() == Some(true)) else { return Ok(()) };
                let hash = shelf.files.put(&*file)?;
                let video = video.map(|video| (video.len, video.width, video.height));
                let entry = Entry { hash, len: file.len(), mime_type: file.mime_type().into(), player_response, video };
                store.keep_song(&key, &entry);
                shelf.files.trim()
            });
            if let Ok(Err(error)) = kept.await {
                tracing::warn!("A song could not be kept on the disk: {error}");
            }
            this.coming().remove(&id);
        });
    }
    fn coming(&self) -> std::sync::MutexGuard<'_, HashSet<String>> {
        self.coming.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
impl CacheFiles {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder, max: AtomicU64::new(u64::MAX) }
    }
    pub fn folder(&self) -> &Path {
        &self.folder
    }
    /// One that takes most of the room would leave none for others.
    pub fn may_keep(&self, len: u64) -> bool {
        len <= self.max.load(SeqCst) / 2
    }
    /// 0 for none. It counts from the next time that anything is put there or measured.
    pub fn set_limit(&self, megabytes: u32) {
        self.max.store(if megabytes == 0 { u64::MAX } else { u64::from(megabytes) * MEGABYTE }, SeqCst);
    }

    /// Copies it there, and returns its hash.
    fn put(&self, file: &dyn File) -> io::Result<String> {
        fs::create_dir_all(&self.folder)?;
        let mut copy = tempfile::NamedTempFile::new_in(&self.folder)?;
        let (mut hash, mut at) = (Sha256::new(), 0);
        while at < file.len() {
            let part = file.read(at, PART)?;
            if part.is_empty() {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            hash.update(&part);
            copy.write_all(&part)?;
            at += part.len() as u64;
        }
        let hash: String = hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
        // Otherwise a power cut could leave a file of the right name and length, but without its content
        copy.as_file().sync_all()?;
        let path = path(&self.folder, &hash);
        fs::create_dir_all(path.parent().unwrap_or(&self.folder))?;
        copy.persist(path)?;
        Ok(hash)
    }
    /// Takes away what was not used for the longest time, if there is too much.
    pub fn trim(&self) -> io::Result<()> {
        let mut files = list(&self.folder)?;
        files.sort_by_key(|file| std::cmp::Reverse(file.used));
        let (mut total, max) = (0, self.max.load(SeqCst));
        for file in files {
            total += file.len;
            if total > max {
                remove(&file.path)?;
            }
        }
        Ok(())
    }
    /// How many there are, and their bytes.
    pub fn count(&self) -> io::Result<(u64, u64)> {
        let files = list(&self.folder)?;
        Ok((files.len() as u64, files.iter().map(|file| file.len).sum()))
    }
    pub fn clear(&self, except: &[Entry]) -> io::Result<()> {
        let except: Vec<_> = except.iter().map(|entry| path(&self.folder, &entry.hash)).collect();
        list(&self.folder)?.iter().filter(|file| !except.contains(&file.path)).try_for_each(|file| remove(&file.path))
    }
}
pub fn size_of(folder: &Path) -> io::Result<u64> {
    Ok(list(folder)?.iter().map(|file| file.len).sum())
}
fn remove(path: &Path) -> io::Result<()> {
    // Somebody else may have been faster
    fs::remove_file(path).or_else(|error| if error.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(error) })
}
fn path(folder: &Path, hash: &str) -> PathBuf {
    let start = |count| hash.get(..count).unwrap_or_default();
    folder.join(start(1)).join(start(2)).join(hash)
}
struct Found {
    path: PathBuf,
    len: u64,
    used: SystemTime,
}
/// All files in it, also further down. None if it isn't there.
fn list(folder: &Path) -> io::Result<Vec<Found>> {
    let entries = match fs::read_dir(folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        entries => entries?,
    };
    let mut files = vec![];
    for entry in entries {
        let entry = entry?;
        // It may be gone by now
        let Ok(about) = entry.metadata() else { continue };
        let (path, used) = (entry.path(), about.modified()?);
        if about.is_dir() {
            files.extend(list(&path)?);
        } else if !entry.file_name().as_encoded_bytes().starts_with(b".") || used.elapsed().is_ok_and(|age| age > UNFINISHED) {
            files.push(Found { path, len: about.len(), used });
        }
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    struct Whole(&'static [u8]);
    impl File for Whole {
        fn len(&self) -> u64 {
            self.0.len() as u64
        }
        fn mime_type(&self) -> &str {
            "audio/webm"
        }
        fn read(&self, at: u64, count: usize) -> io::Result<Bytes> {
            Ok(Bytes::from_static(self.0).slice(at as usize..self.0.len().min(at as usize + count)))
        }
        fn is_whole(&self) -> Option<bool> {
            Some(true)
        }
    }
    const LONG: Duration = Duration::from_secs(60);

    struct Trial {
        home: tempfile::TempDir,
        store: Arc<Store>,
        shelf: Arc<SongShelf>,
    }
    impl Trial {
        fn new(max: u64) -> Self {
            let home = tempfile::tempdir().unwrap();
            let store = Arc::new(Store::open(&home.path().join("cache.db"), &home.path().join("me.db"), None).unwrap());
            let files = CacheFiles { folder: home.path().join("cache"), max: max.into() };
            let shelf = Arc::new(SongShelf::new(Arc::new(files)));
            Self { home, store, shelf }
        }
        async fn keep(&self, id: &str, content: &'static [u8]) {
            let video = Some(Video { len: 9, width: 4, height: 3 });
            self.shelf.keep(Arc::downgrade(&self.store), id.into(), Arc::new(Whole(content)), json!({ "is": id }), video);
            while self.shelf.coming().contains(id) {
                sleep(Duration::from_millis(5)).await;
            }
        }
        fn get(&self, id: &str) -> Option<Kept> {
            self.shelf.get(&self.store, id, LONG)
        }
    }

    #[tokio::test]
    async fn a_song_is_found_by_its_id_in_a_file_named_after_its_content() {
        let trial = Trial::new(1000);
        assert!(trial.get("a").is_none());
        trial.keep("a", b"abc").await;
        trial.keep("same", b"abc").await;
        let name = "cache/b/ba/ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(fs::read(trial.home.path().join(name)).unwrap(), b"abc");
        assert_eq!(trial.shelf.files.count().unwrap(), (1, 3));
        let kept = trial.get("a").unwrap();
        assert_eq!((kept.len(), kept.mime_type(), &kept.entry.player_response), (3, "audio/webm", &json!({ "is": "a" })));
        assert_eq!(kept.entry.video(), Some(Video { len: 9, width: 4, height: 3 }));
        assert_eq!((&kept.read(1, 10).unwrap()[..], kept.read(3, 10).unwrap().len()), (&b"bc"[..], 0));
        assert!(trial.shelf.get(&trial.store, "a", Duration::ZERO).is_none(), "too old");

        fs::write(trial.home.path().join(name), "cut").unwrap();
        fs::write(trial.home.path().join(name), "c").unwrap();
        assert!(trial.get("same").is_none(), "damaged");
    }

    #[tokio::test]
    async fn the_one_that_was_not_used_for_longest_makes_room() {
        let trial = Trial::new(6);
        for (id, content) in [("a", b"aaa"), ("b", b"bbb")] {
            trial.keep(id, content).await;
            sleep(Duration::from_millis(20)).await;
        }
        assert!(trial.get("a").is_some());
        sleep(Duration::from_millis(20)).await;
        trial.keep("c", b"ccc").await;
        assert_eq!(["a", "b", "c"].map(|id| trial.get(id).is_some()), [true, false, true]);
        assert!(!trial.shelf.files.may_keep(4));
        // Without a limit
        trial.shelf.files.set_limit(0);
        trial.keep("b", b"bbb").await;
        assert_eq!(trial.shelf.files.count().unwrap(), (3, 9));
        trial.shelf.files.clear(&[trial.get("c").unwrap().entry]).unwrap();
        assert_eq!(["a", "b", "c"].map(|id| trial.get(id).is_some()), [false, false, true]);
    }
}
