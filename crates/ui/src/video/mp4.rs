//! Reads the one kind of file that videos come in: fragmented MP4 with H.264, no sound, and an index of its parts at the start. It
//! comes from outside, so nothing in it is relied on.
use std::ops::Range;

use anyhow::{Context, Result, bail, ensure};

/// Between two units, as decoders want it.
const START_CODE: [u8; 4] = [0, 0, 0, 1];
/// Of frames in one part. They are some seconds long.
const MOST_FRAMES: usize = 10_000;

/// What the start of a file says about the rest.
#[derive(Debug)]
pub struct Index {
    /// For the decoder, before the first frame of a part.
    pub setup: Vec<u8>,
    /// Of the number in front of each unit.
    length_size: usize,
    timescale: f64,
    /// What the file calls 0 seconds.
    zero: i64,
    defaults: Defaults,
    parts: Vec<Part>,
}
/// Can be decoded without the ones before it.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub bytes: Range<u64>,
    /// In seconds.
    pub start: f64,
    pub end: f64,
}
#[derive(Debug, Clone, Copy, Default)]
struct Defaults {
    duration: u32,
    size: u32,
}
/// Of one part, in the order in which they are decoded.
#[derive(Debug, Default)]
pub struct Frames {
    pub units: Vec<Vec<u8>>,
    /// When they are shown, in that order. The first ones to come out of the decoder may not be the first that went in.
    pub times: Vec<f64>,
}

impl Index {
    /// None if there is more of it than `start`.
    pub fn read(start: &[u8]) -> Result<Option<Self>> {
        let (mut movie, mut at) = (None, 0);
        while let Some((kind, body)) = next_box(start, at) {
            // Boxes in front may be large, and the rest of them isn't here
            let Some(bytes) = start.get(body.clone()) else { return Ok(None) };
            match &kind {
                b"moov" => movie = Some(bytes),
                b"sidx" => return Self::of(movie.context("the index comes first")?, bytes, body.end as u64).map(Some),
                b"moof" | b"mdat" => bail!("there is no index"),
                _ => {}
            }
            ensure!(body.end > at, "a box without an end");
            at = body.end;
        }
        Ok(None)
    }
    fn of(movie: &[u8], index: &[u8], after: u64) -> Result<Self> {
        let track = find(movie, &[b"trak"]).context("no track")?;
        let entry = find(track, &[b"mdia", b"minf", b"stbl", b"stsd"]).context("no description")?;
        let picture = find(entry.get(8..).unwrap_or_default(), &[b"avc1"]).context("not H.264")?;
        let config = find(picture.get(78..).unwrap_or_default(), &[b"avcC"]).context("no settings for the decoder")?;
        let (setup, length_size) = settings(config)?;

        let header = find(track, &[b"mdia", b"mdhd"]).context("no time")?;
        let timescale = Reader(header).skip(if header.first() == Some(&1) { 20 } else { 12 })?.u32()?;
        ensure!(timescale > 0, "no time");
        let defaults = find(movie, &[b"mvex", b"trex"]).map(|body| {
            let mut body = Reader(body).skip(12)?;
            anyhow::Ok(Defaults { duration: body.u32()?, size: body.u32()? })
        });
        // Frames that are shown out of order make the first one late, which this takes back
        let zero = find(track, &[b"edts", b"elst"]).map(|body| {
            let long = body.first() == Some(&1);
            let mut body = Reader(body).skip(if long { 16 } else { 12 })?;
            anyhow::Ok(if long { body.u64()? as i64 } else { i64::from(body.u32()? as i32) })
        });
        let (timescale, (parts, first)) = (f64::from(timescale), parts(index, after)?);
        let zero = zero.transpose()?.filter(|zero| *zero > 0).unwrap_or((first * timescale).round() as i64);
        Ok(Self { setup, length_size, timescale, zero, defaults: defaults.transpose()?.unwrap_or_default(), parts })
    }

    pub fn part(&self, number: usize) -> Option<&Part> {
        self.parts.get(number)
    }
    /// The one that is on at that time.
    pub fn part_at(&self, seconds: f64) -> usize {
        self.parts.iter().rposition(|part| part.start <= seconds).unwrap_or(0)
    }

    /// `bytes`: all of a part.
    pub fn frames(&self, bytes: &[u8]) -> Result<Frames> {
        let (mut frames, mut at, mut fragment) = (Frames::default(), 0, None);
        while let Some((kind, body)) = next_box(bytes, at) {
            let content = bytes.get(body.clone()).context("a part breaks off")?;
            match &kind {
                b"moof" => fragment = Some((at, content)),
                b"mdat" => {
                    let (start, fragment) = fragment.take().context("frames without a list")?;
                    self.fragment(fragment, bytes.get(start..body.end).unwrap_or_default(), &mut frames)?;
                }
                _ => {}
            }
            ensure!(body.end > at, "a box without an end");
            at = body.end;
        }
        ensure!(fragment.is_none() && !frames.units.is_empty(), "a part breaks off");
        frames.times.sort_by(f64::total_cmp);
        Ok(frames)
    }
    /// `bytes`: from its list up to the end of its frames.
    fn fragment(&self, list: &[u8], bytes: &[u8], frames: &mut Frames) -> Result<()> {
        let track = find(list, &[b"traf"]).context("no track")?;
        let mut header = Reader(find(track, &[b"tfhd"]).context("no header")?);
        let flags = header.u32()?;
        ensure!(flags & 0x1 == 0, "places count from the start of the file");
        header = header.skip(4 + if flags & 0x2 == 0 { 0 } else { 4 })?;
        let duration = if flags & 0x8 == 0 { self.defaults.duration } else { header.u32()? };
        let size = if flags & 0x10 == 0 { self.defaults.size } else { header.u32()? };
        let time = find(track, &[b"tfdt"]).context("no time")?;
        let mut time = {
            let mut body = Reader(time).skip(4)?;
            if time[0] == 1 { body.u64()? } else { body.u32()?.into() }
        };

        let (mut at, mut place) = (0, 0);
        while let Some((kind, body)) = next_box(track, at) {
            at = body.end;
            let Some(run) = track.get(body).filter(|_| &kind == b"trun") else { continue };
            let mut run = Reader(run);
            let flags = run.u32()?;
            let count = run.u32()? as usize;
            ensure!(count <= MOST_FRAMES && frames.units.len() <= MOST_FRAMES, "too many frames");
            if flags & 0x1 != 0 {
                place = run.u32()? as usize;
            }
            if flags & 0x4 != 0 {
                run = run.skip(4)?;
            }
            for _ in 0..count {
                let duration = if flags & 0x100 == 0 { duration } else { run.u32()? };
                let size = if flags & 0x200 == 0 { size } else { run.u32()? } as usize;
                if flags & 0x400 != 0 {
                    run = run.skip(4)?;
                }
                // Those of older files are never negative, nor large enough to look like it
                let late = if flags & 0x800 == 0 { 0 } else { run.u32()? as i32 };
                let end = place.checked_add(size).context("an odd size")?;
                frames.units.push(self.unit(bytes.get(place..end).context("a frame breaks off")?)?);
                let shown = i64::try_from(time)?.saturating_add(late.into()).saturating_sub(self.zero);
                frames.times.push(shown as f64 / self.timescale);
                (place, time) = (end, time.saturating_add(duration.into()));
            }
        }
        Ok(())
    }
    /// With start codes instead of lengths.
    fn unit(&self, mut frame: &[u8]) -> Result<Vec<u8>> {
        let mut unit = Vec::with_capacity(frame.len() + 16);
        while !frame.is_empty() {
            let (length, rest) = frame.split_at_checked(self.length_size).context("an odd frame")?;
            let length = length.iter().fold(0, |length, byte| length << 8 | usize::from(*byte));
            let (part, rest) = rest.split_at_checked(length).context("an odd frame")?;
            unit.extend(START_CODE);
            unit.extend(part);
            frame = rest;
        }
        Ok(unit)
    }
}

/// And when the first frame is shown, in seconds. `after`: where what the index is about begins.
fn parts(index: &[u8], after: u64) -> Result<(Vec<Part>, f64)> {
    let long = index.first() == Some(&1);
    let mut body = Reader(index).skip(8)?;
    let timescale = f64::from(body.u32()?);
    ensure!(timescale > 0., "no time");
    let (mut time, first) = if long { (body.u64()?, body.u64()?) } else { (u64::from(body.u32()?), u64::from(body.u32()?)) };
    // Some files count from their first frame, and others from what they call 0
    let origin = time;
    let mut at = after.checked_add(first).context("an odd place")?;
    let count = body.skip(2)?;
    let mut body = Reader(count.0);
    let count = body.u16()?;
    let mut parts = Vec::with_capacity(count.into());
    for _ in 0..count {
        let (size, duration) = (body.u32()?, body.u32()?);
        ensure!(size >> 31 == 0, "an index of indexes");
        body = body.skip(4)?;
        let (end, until) = (at.checked_add(size.into()), time.checked_add(duration.into()));
        let (Some(end), Some(until)) = (end, until) else { bail!("an odd size") };
        parts.push(Part { bytes: at..end, start: (time - origin) as f64 / timescale, end: (until - origin) as f64 / timescale });
        (at, time) = (end, until);
    }
    ensure!(!parts.is_empty(), "nothing in it");
    Ok((parts, origin as f64 / timescale))
}
/// The units that describe the video, and how long the numbers in front of the others are.
fn settings(config: &[u8]) -> Result<(Vec<u8>, usize)> {
    let mut body = Reader(config).skip(4)?;
    let length_size = usize::from(body.u8()? & 3) + 1;
    let mut setup = vec![];
    // Of the sequence, then of the pictures
    for mask in [0x1f, 0xff] {
        for _ in 0..body.u8()? & mask {
            let length = body.u16()?.into();
            setup.extend(START_CODE);
            setup.extend(body.take(length)?);
        }
    }
    Ok((setup, length_size))
}

/// The kind of the box at `at`, and where its content is. That may be past the end of `bytes`.
fn next_box(bytes: &[u8], at: usize) -> Option<([u8; 4], Range<usize>)> {
    let mut header = Reader(bytes.get(at..)?);
    let size = header.u32().ok()?;
    let kind = header.take(4).ok()?.try_into().ok()?;
    let (size, start) = match size {
        0 => (bytes.len() - at, 8),
        1 => (usize::try_from(header.u64().ok()?).ok()?, 16),
        size => (size as usize, 8),
    };
    Some((kind, at + start..at.checked_add(size.max(start))?))
}
/// The content of a box in a box in a box.
fn find<'a>(bytes: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
    let Some((name, path)) = path.split_first() else { return Some(bytes) };
    let mut at = 0;
    while let Some((kind, body)) = next_box(bytes, at) {
        if kind == **name {
            return find(bytes.get(body)?, path);
        }
        at = body.end;
    }
    None
}

struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count).context("it breaks off")?;
        self.0 = rest;
        Ok(taken)
    }
    fn skip(mut self, count: usize) -> Result<Self> {
        self.take(count)?;
        Ok(self)
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(self.take(2)?.try_into()?))
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into()?))
    }
    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_be_bytes(self.take(8)?.try_into()?))
    }
}

#[cfg(test)]
mod tests {
    use avocado_testkit::VIDEO;

    use super::*;

    #[test]
    fn finds_every_frame() {
        let index = Index::read(VIDEO).unwrap().unwrap();
        assert_eq!(index.parts.len(), 4);
        assert_eq!((index.part_at(-1.), index.part_at(4.99), index.part_at(5.), index.part_at(99.)), (0, 0, 1, 3));
        let mut times = vec![];
        for part in &index.parts {
            let frames = index.frames(&VIDEO[part.bytes.start as usize..part.bytes.end as usize]).unwrap();
            assert_eq!(frames.units.len(), frames.times.len());
            assert!(frames.units.iter().all(|unit| unit.starts_with(&START_CODE)));
            times.extend(frames.times);
        }
        assert_eq!(times.len(), 200);
        for (i, time) in times.iter().enumerate() {
            assert!((time - i as f64 / 10.).abs() < 1e-6, "{i} at {time}");
        }
    }

    #[test]
    fn survives_anything() {
        let whole = Index::read(VIDEO).unwrap().unwrap();
        let part = whole.parts[0].bytes.start as usize..whole.parts[0].bytes.end as usize;
        for end in 0..part.start {
            assert!(Index::read(&VIDEO[..end]).unwrap().is_none(), "{end}");
        }
        for end in part.start + 8..part.end {
            assert!(whole.frames(&VIDEO[part.start..end]).is_err(), "{end}");
        }
        for at in 0..part.end {
            for value in [0, 1, 0x7f, 0xff] {
                let mut bytes = VIDEO[..part.end].to_vec();
                bytes[at] = value;
                // Whatever comes of it
                if let Ok(Some(index)) = Index::read(&bytes) {
                    let _ = index.frames(&bytes[part.clone()]);
                }
            }
        }
    }
}
