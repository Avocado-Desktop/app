//! A song that can be played while it is still being downloaded.
use std::fs::File;
use std::io::{self, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use futures::StreamExt;
use reqwest::{RequestBuilder, Response};
use tokio::sync::Notify;

use crate::shelf::read_at;

const CHUNK: u64 = 256 * 1024;
const TRIES: u32 = 4;
/// Before the second try; the later ones wait longer.
const PAUSE: Duration = Duration::from_millis(500);
const IDLE: Duration = Duration::from_secs(5);

/// For what is only downloaded as it is needed.
#[derive(Debug, Clone, Copy)]
pub struct Pace {
    /// How far, in bytes.
    pub ahead: u64,
    /// With half of it there, the rest is downloaded too.
    pub complete: bool,
}

/// Where a song or a video comes from.
pub struct Source {
    /// Asks for a part of it. Its address may give access to the song, so it isn't for the log.
    pub request: Box<dyn Fn(Range<u64>) -> RequestBuilder + Send + Sync>,
    pub len: u64,
    /// None: all of it at once.
    pub pace: Option<Pace>,
}

/// Clones share what was downloaded. The download ends with the last of them.
#[derive(Clone)]
pub struct Stream(Arc<Inner>);

struct Inner {
    len: u64,
    /// Has no name, so it is gone when nobody needs it any more, whatever happens. None if there can't be one.
    file: Option<Mutex<File>>,
    state: Mutex<State>,
    arrived: Condvar,
    /// Another part is wanted.
    asked: Arc<Notify>,
}
#[derive(Clone)]
enum Chunk {
    Missing,
    OnDisk,
    /// Only if it couldn't be written, such as when the disk is full.
    InMemory(Bytes),
}
struct State {
    chunks: Vec<Chunk>,
    /// The chunk that was last read from: the download goes on from there.
    wanted: usize,
    failed: bool,
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn put(&self, index: usize, bytes: Bytes) {
        let write = |file: &Mutex<File>| {
            let mut file = file.lock().unwrap_or_else(|e| e.into_inner());
            file.seek(SeekFrom::Start(index as u64 * CHUNK))?;
            file.write_all(&bytes)
        };
        let written = self.file.as_ref().map(write);
        if let Some(Err(error)) = &written {
            tracing::warn!("A part of a song stays in memory: {error}");
        }
        self.state().chunks[index] = if let Some(Ok(())) = written { Chunk::OnDisk } else { Chunk::InMemory(bytes) };
        self.arrived.notify_all();
    }
    fn fail(&self) {
        self.state().failed = true;
        self.arrived.notify_all();
    }
}

impl Stream {
    /// Its file goes into the folder.
    fn new(len: u64, folder: &Path) -> Self {
        let made = std::fs::create_dir_all(folder).and_then(|()| tempfile::tempfile_in(folder));
        let file = made.inspect_err(|error| tracing::warn!("A song stays in memory: {error}")).ok().map(Mutex::new);
        let chunks = vec![Chunk::Missing; usize::try_from(len.div_ceil(CHUNK)).unwrap_or_default()];
        Self(Arc::new(Inner {
            len,
            file,
            state: Mutex::new(State { chunks, wanted: 0, failed: false }),
            arrived: Condvar::new(),
            asked: Arc::default(),
        }))
    }

    /// Starts to download it. `None` if the server won't send all of it, which shows at its end.
    pub async fn open(source: Source, folder: &Path) -> Result<Option<Self>, reqwest::Error> {
        let Some(last) = usize::try_from(source.len.div_ceil(CHUNK)).unwrap_or_default().checked_sub(1) else { return Ok(None) };
        let (start, end) = tokio::join!(source.read_chunk(0), source.read_chunk(last));
        let (Some(start), Some(end)) = (start?, end?) else { return Ok(None) };
        let stream = Self::new(source.len, folder);
        stream.0.put(last, end);
        stream.0.put(0, start);
        tokio::spawn(download(source, Arc::downgrade(&stream.0), stream.0.asked.clone()));
        Ok(Some(stream))
    }

    /// Of a server that only sends all of it. It can be read while it arrives, if its length is known.
    pub async fn whole(response: Response, folder: &Path) -> Result<Option<Self>, reqwest::Error> {
        let Some(len) = response.content_length().filter(|len| *len > 0) else {
            let bytes = response.bytes().await.map_err(reqwest::Error::without_url)?;
            if bytes.is_empty() {
                return Ok(None);
            }
            let stream = Self::new(bytes.len() as u64, folder);
            for (index, at) in (0..bytes.len()).step_by(CHUNK as usize).enumerate() {
                stream.0.put(index, bytes.slice(at..bytes.len().min(at + CHUNK as usize)));
            }
            return Ok(Some(stream));
        };
        let stream = Self::new(len, folder);
        tokio::spawn(receive(response, Arc::downgrade(&stream.0)));
        Ok(Some(stream))
    }

    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> u64 {
        self.0.len
    }

    /// The download was broken off, so what is missing won't come.
    pub fn has_failed(&self) -> bool {
        self.0.state().failed
    }

    /// None while the download is under way.
    pub fn is_whole(&self) -> Option<bool> {
        let state = self.0.state();
        if state.failed { Some(false) } else { (!state.chunks.iter().any(|chunk| matches!(chunk, Chunk::Missing))).then_some(true) }
    }

    /// Up to `count` bytes, and none only at the end. Blocks until they are there.
    pub fn read(&self, at: u64, count: usize) -> io::Result<Bytes> {
        if at >= self.0.len || count == 0 {
            return Ok(Bytes::new());
        }
        let (index, offset) = ((at / CHUNK) as usize, (at % CHUNK) as usize);
        let mut state = self.0.state();
        state.wanted = index;
        self.0.asked.notify_one();
        loop {
            match (&state.chunks[index], &self.0.file) {
                (Chunk::InMemory(chunk), _) => return Ok(chunk.slice(offset..chunk.len().min(offset.saturating_add(count)))),
                (Chunk::OnDisk, Some(file)) => {
                    drop(state);
                    let rest = (self.0.len - at).min(CHUNK - offset as u64);
                    return read_at(file, at, rest.min(count as u64) as usize);
                }
                _ => {}
            }
            if state.failed {
                return Err(io::Error::new(io::ErrorKind::ConnectionAborted, "the download was broken off"));
            }
            state = self.0.arrived.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }
}

/// In one go, from its start to its end.
async fn receive(response: Response, stream: Weak<Inner>) {
    let mut parts = response.bytes_stream();
    let (mut index, mut kept) = (0, BytesMut::new());
    let mut going = true;
    while going {
        match parts.next().await {
            Some(Ok(part)) => kept.extend_from_slice(&part),
            Some(Err(error)) => {
                tracing::warn!("The rest of a song: {}", error.without_url());
                going = false;
            }
            None => going = false,
        }
        let Some(stream) = stream.upgrade() else { return };
        let count = stream.state().chunks.len();
        while index < count {
            let size = (stream.len - index as u64 * CHUNK).min(CHUNK) as usize;
            if kept.len() < size {
                break;
            }
            // What comes next would otherwise keep all of the memory that it was a part of
            stream.put(index, Bytes::copy_from_slice(&kept.split_to(size)));
            index += 1;
        }
        if !going && index < count {
            stream.fail();
        }
    }
}

async fn download(source: Source, stream: Weak<Inner>, asked: Arc<Notify>) {
    loop {
        let index = {
            let Some(stream) = stream.upgrade() else { return };
            let state = stream.state();
            let missing = |from: usize| state.chunks[from..].iter().position(|chunk| matches!(chunk, Chunk::Missing)).map(|at| from + at);
            let Some(index) = missing(state.wanted).or_else(|| missing(0)) else { return };
            let can_wait = source.pace.is_some_and(|pace| {
                let there = state.chunks.iter().filter(|chunk| !matches!(chunk, Chunk::Missing)).count();
                let is_near = (state.wanted..=state.wanted + (pace.ahead / CHUNK) as usize).contains(&index);
                !is_near && !(pace.complete && there * 2 >= state.chunks.len())
            });
            (!can_wait).then_some(index)
        };
        let Some(index) = index else {
            // Now and then it looks whether anybody still needs the rest
            let _ = tokio::time::timeout(IDLE, asked.notified()).await;
            continue;
        };
        let mut chunk = None;
        for tried in 0..TRIES {
            tokio::time::sleep(PAUSE * tried * tried).await;
            match source.read_chunk(index).await {
                Ok(Some(bytes)) => {
                    chunk = Some(bytes);
                    break;
                }
                Ok(None) => {
                    tracing::warn!("A part of a song was refused");
                    if source.pace.is_some() {
                        // Its address expired, which happens during a long pause. Another one can be asked for
                        break;
                    }
                }
                Err(error) => tracing::warn!("A part of a song: {error}"),
            }
        }
        let Some(stream) = stream.upgrade() else { return };
        match chunk {
            Some(chunk) => stream.put(index, chunk),
            None => return stream.fail(),
        }
    }
}

impl Source {
    /// `None` if it was refused.
    async fn read_chunk(&self, index: usize) -> Result<Option<Bytes>, reqwest::Error> {
        let start = index as u64 * CHUNK;
        let end = self.len.min(start + CHUNK);
        let response = (self.request)(start..end).send().await.map_err(reqwest::Error::without_url)?;
        if !response.status().is_success() {
            return Ok(None);
        }
        let bytes = response.bytes().await.map_err(reqwest::Error::without_url)?;
        Ok(Some(bytes).filter(|bytes| bytes.len() as u64 == end - start))
    }
}

#[cfg(test)]
mod tests {
    use reqwest::Client;
    use wiremock::matchers::query_param;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    #[tokio::test]
    async fn a_download_that_breaks_off_ends_the_waiting() {
        let server = MockServer::start().await;
        let len = 3 * CHUNK;
        for index in [0, 2] {
            let range = format!("{}-{}", index * CHUNK, (index + 1) * CHUNK - 1);
            let part = ResponseTemplate::new(200).set_body_bytes(vec![index as u8; CHUNK as usize]);
            Mock::given(query_param("range", range)).respond_with(part).mount(&server).await;
        }
        // Everything else is a 404
        let url = server.uri();
        let request = move |part: Range<u64>| Client::new().get(format!("{url}/?range={}-{}", part.start, part.end - 1));
        let source = Source { request: Box::new(request), len, pace: None };
        let home = tempfile::tempdir().unwrap();
        let stream = Stream::open(source, home.path()).await.unwrap().unwrap();
        assert!(!stream.has_failed());
        let reader = stream.clone();
        let missing = tokio::task::spawn_blocking(move || reader.read(CHUNK, 1)).await.unwrap();
        assert_eq!(missing.unwrap_err().kind(), io::ErrorKind::ConnectionAborted);
        assert!(stream.has_failed() && stream.is_whole() == Some(false));
        assert_eq!(stream.read(2 * CHUNK, 1).unwrap()[..], [2]);
    }

    #[tokio::test]
    async fn a_video_is_downloaded_as_it_is_watched_and_finished_after_half() {
        for complete in [true, false] {
            let server = MockServer::start().await;
            let part = ResponseTemplate::new(200).set_body_bytes(vec![7; CHUNK as usize]);
            Mock::given(wiremock::matchers::any()).respond_with(part).mount(&server).await;
            let (url, home) = (server.uri(), tempfile::tempdir().unwrap());
            let request = move |part: Range<u64>| Client::new().get(format!("{url}/{}", part.start));
            let pace = Some(Pace { ahead: 2 * CHUNK, complete });
            let source = Source { request: Box::new(request), len: 12 * CHUNK, pace };
            let stream = Stream::open(source, home.path()).await.unwrap().unwrap();
            // Of 12, the first and the last come at once
            let there = async |count: usize| {
                let mut requests = 0;
                for _ in 0..200 {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                    requests = server.received_requests().await.unwrap().len();
                    if requests >= count {
                        break;
                    }
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
                assert_eq!((requests, server.received_requests().await.unwrap().len()), (count, count));
            };
            there(4).await;
            assert_eq!(stream.is_whole(), None);
            let read = async |index: u64| {
                let stream = stream.clone();
                assert_eq!(tokio::task::spawn_blocking(move || stream.read(index * CHUNK, 1)).await.unwrap().unwrap()[..], [7]);
            };
            read(4).await;
            there(if complete { 12 } else { 7 }).await;
            assert_eq!(stream.is_whole(), complete.then_some(true));
        }
    }

    #[tokio::test]
    async fn a_song_that_only_comes_whole_can_be_read_too() {
        let home = tempfile::tempdir().unwrap();
        // Nothing can be written in a folder that is a file
        let blocked = home.path().join("file");
        std::fs::write(&blocked, "").unwrap();
        for folder in [home.path(), &blocked] {
            comes_whole(folder).await;
        }
        assert_eq!(std::fs::read_dir(home.path()).unwrap().count(), 1);
    }
    async fn comes_whole(folder: &Path) {
        let server = MockServer::start().await;
        let song: Vec<u8> = (0..2 * CHUNK + 5).map(|at| (at % 251) as u8).collect();
        Mock::given(wiremock::matchers::any()).respond_with(ResponseTemplate::new(200).set_body_bytes(song.clone())).mount(&server).await;
        let stream = Stream::whole(reqwest::get(server.uri()).await.unwrap(), folder).await.unwrap().unwrap();
        assert_eq!(stream.len(), song.len() as u64);
        let read = tokio::task::spawn_blocking(move || {
            let mut read = vec![];
            while read.len() < song.len() {
                read.extend(stream.read(read.len() as u64, usize::MAX).unwrap());
            }
            read == song && stream.is_whole() == Some(true)
        });
        assert!(read.await.unwrap());
    }
}
