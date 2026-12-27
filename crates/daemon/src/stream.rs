//! A song that can be played while it is still being downloaded.
use std::io;
use std::ops::Range;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use futures::StreamExt;
use reqwest::{RequestBuilder, Response};

const CHUNK: u64 = 256 * 1024;
const TRIES: u32 = 4;
/// Before the second try; the later ones wait longer.
const PAUSE: Duration = Duration::from_millis(500);

/// Where a song comes from.
pub struct Source {
    /// Asks for a part of it. Its address may give access to the song, so it isn't for the log.
    pub request: Box<dyn Fn(Range<u64>) -> RequestBuilder + Send + Sync>,
    pub len: u64,
}

/// Clones share what was downloaded. The download ends with the last of them.
#[derive(Clone)]
pub struct Stream(Arc<Inner>);

struct Inner {
    len: u64,
    state: Mutex<State>,
    arrived: Condvar,
}
struct State {
    chunks: Vec<Option<Bytes>>,
    /// The chunk that was last read from: the download goes on from there.
    wanted: usize,
    failed: bool,
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Stream {
    fn new(len: u64, chunks: Vec<Option<Bytes>>) -> Self {
        Self(Arc::new(Inner { len, state: Mutex::new(State { chunks, wanted: 0, failed: false }), arrived: Condvar::new() }))
    }

    /// Starts to download it. `None` if the server won't send all of it, which shows at its end.
    pub async fn open(source: Source) -> Result<Option<Self>, reqwest::Error> {
        let mut chunks = vec![None; usize::try_from(source.len.div_ceil(CHUNK)).unwrap_or_default()];
        let Some(last) = chunks.len().checked_sub(1) else { return Ok(None) };
        let (start, end) = tokio::join!(source.read_chunk(0), source.read_chunk(last));
        let (Some(start), Some(end)) = (start?, end?) else { return Ok(None) };
        chunks[last] = Some(end);
        chunks[0] = Some(start);
        let stream = Self::new(source.len, chunks);
        tokio::spawn(download(source, Arc::downgrade(&stream.0)));
        Ok(Some(stream))
    }

    /// Of a server that only sends all of it. It can be read while it arrives, if its length is known.
    pub async fn whole(response: Response) -> Result<Option<Self>, reqwest::Error> {
        let Some(len) = response.content_length().filter(|len| *len > 0) else {
            let bytes = response.bytes().await.map_err(reqwest::Error::without_url)?;
            let part = |at: usize| Some(bytes.slice(at..bytes.len().min(at + CHUNK as usize)));
            let chunks: Vec<_> = (0..bytes.len()).step_by(CHUNK as usize).map(part).collect();
            return Ok((!chunks.is_empty()).then(|| Self::new(bytes.len() as u64, chunks)));
        };
        let stream = Self::new(len, vec![None; usize::try_from(len.div_ceil(CHUNK)).unwrap_or_default()]);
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

    /// Up to `count` bytes, and none only at the end. Blocks until they are there.
    pub fn read(&self, at: u64, count: usize) -> io::Result<Bytes> {
        if at >= self.0.len || count == 0 {
            return Ok(Bytes::new());
        }
        let (index, offset) = ((at / CHUNK) as usize, (at % CHUNK) as usize);
        let mut state = self.0.state();
        state.wanted = index;
        loop {
            if let Some(chunk) = &state.chunks[index] {
                return Ok(chunk.slice(offset..chunk.len().min(offset.saturating_add(count))));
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
        let mut state = stream.state();
        while let Some(chunk) = state.chunks.get_mut(index) {
            let size = (stream.len - index as u64 * CHUNK).min(CHUNK) as usize;
            if kept.len() < size {
                break;
            }
            *chunk = Some(kept.split_to(size).freeze());
            index += 1;
        }
        state.failed = !going && index < state.chunks.len();
        stream.arrived.notify_all();
    }
}

async fn download(source: Source, stream: Weak<Inner>) {
    loop {
        let index = {
            let Some(stream) = stream.upgrade() else { return };
            let state = stream.state();
            let missing = |from: usize| state.chunks[from..].iter().position(Option::is_none).map(|at| from + at);
            let Some(index) = missing(state.wanted).or_else(|| missing(0)) else { return };
            index
        };
        let mut chunk = None;
        for tried in 0..TRIES {
            tokio::time::sleep(PAUSE * tried * tried).await;
            match source.read_chunk(index).await {
                Ok(Some(bytes)) => {
                    chunk = Some(bytes);
                    break;
                }
                Ok(None) => tracing::warn!("A part of a song was refused"),
                Err(error) => tracing::warn!("A part of a song: {error}"),
            }
        }
        let Some(stream) = stream.upgrade() else { return };
        let mut state = stream.state();
        state.failed = chunk.is_none();
        state.chunks[index] = chunk;
        stream.arrived.notify_all();
        if state.failed {
            return;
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
        let source = Source { request: Box::new(request), len };
        let stream = Stream::open(source).await.unwrap().unwrap();
        assert!(!stream.has_failed());
        let reader = stream.clone();
        let missing = tokio::task::spawn_blocking(move || reader.read(CHUNK, 1)).await.unwrap();
        assert_eq!(missing.unwrap_err().kind(), io::ErrorKind::ConnectionAborted);
        assert!(stream.has_failed());
        assert_eq!(stream.read(2 * CHUNK, 1).unwrap()[..], [2]);
    }

    #[tokio::test]
    async fn a_song_that_only_comes_whole_can_be_read_too() {
        let server = MockServer::start().await;
        let song: Vec<u8> = (0..2 * CHUNK + 5).map(|at| (at % 251) as u8).collect();
        Mock::given(wiremock::matchers::any()).respond_with(ResponseTemplate::new(200).set_body_bytes(song.clone())).mount(&server).await;
        let stream = Stream::whole(reqwest::get(server.uri()).await.unwrap()).await.unwrap().unwrap();
        assert_eq!(stream.len(), song.len() as u64);
        let read = tokio::task::spawn_blocking(move || {
            let mut read = vec![];
            while read.len() < song.len() {
                read.extend(stream.read(read.len() as u64, usize::MAX).unwrap());
            }
            read == song
        });
        assert!(read.await.unwrap());
    }
}
