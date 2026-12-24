import type { Track } from '../catalog/seed.ts';
import { RATE, compose, loudness, renderBar, type Song } from './synth.ts';

/** Serves the synthesized songs as WAV files that were never written: any byte range is rendered when asked for. */
const HEADER = 44;
const FRAME_BYTES = 4;
export const BITRATE = RATE * FRAME_BYTES * 8;
/** What YouTube also aims for is a common loudness; this one is relative to full scale. */
const TARGET_DB = -18;

const songs = new Map<string, { song: Song; loudnessDb: number }>();
function songOf(track: Track) {
  let known = songs.get(track.videoId);
  if (!known) {
    const song = compose(track);
    known = { song, loudnessDb: Math.round((loudness(song) - TARGET_DB) * 100) / 100 };
    songs.set(track.videoId, known);
  }
  return known;
}
export const loudnessOf = (track: Track) => songOf(track).loudnessDb;
export const sizeOf = (track: Track) => HEADER + track.seconds * RATE * FRAME_BYTES;

/** Recently rendered bars: players ask for overlapping ranges, and choruses of the same song again when seeking. */
const MAX_BARS = 64;
const cache = new Map<string, Uint8Array>();
function barBytes(song: Song, bar: number): Uint8Array {
  const key = `${song.track.videoId}/${bar}`;
  const hit = cache.get(key);
  cache.delete(key);
  const samples = hit ? undefined : renderBar(song, bar);
  const bytes = hit ?? new Uint8Array(samples!.buffer);
  cache.set(key, bytes);
  if (cache.size > MAX_BARS) cache.delete(cache.keys().next().value!);
  return bytes;
}
function header(dataBytes: number): Uint8Array {
  const h = Buffer.alloc(HEADER);
  h.write('RIFF', 0); h.writeUInt32LE(36 + dataBytes, 4); h.write('WAVEfmt ', 8);
  h.writeUInt32LE(16, 16); h.writeUInt16LE(1, 20); h.writeUInt16LE(2, 22);
  h.writeUInt32LE(RATE, 24); h.writeUInt32LE(RATE * FRAME_BYTES, 28); h.writeUInt16LE(FRAME_BYTES, 32); h.writeUInt16LE(16, 34);
  h.write('data', 36); h.writeUInt32LE(dataBytes, 40);
  return new Uint8Array(h);
}

/** `undefined` for a header to ignore, `null` for one that can't be satisfied. */
export function parseRange(value: string | undefined, size: number): { start: number; end: number } | undefined | null {
  const match = /^bytes=(\d*)-(\d*)$/.exec(value ?? '');
  if (!match || (!match[1] && !match[2])) return undefined;
  const start = match[1] ? Number(match[1]) : Math.max(0, size - Number(match[2]));
  const end = match[1] && match[2] ? Math.min(Number(match[2]), size - 1) : size - 1;
  return start > end || start >= size ? null : { start, end };
}

/** Answers with the part of a file that was asked for; `end` is inclusive, as in the header. */
function ranged(size: number, type: string, rangeHeader: string | undefined, body: (start: number, end: number) => BodyInit): Response {
  const range = parseRange(rangeHeader, size);
  const headers = { 'content-type': type, 'accept-ranges': 'bytes', 'cache-control': 'no-store' };
  if (range === null) return new Response(null, { status: 416, headers: { ...headers, 'content-range': `bytes */${size}` } });
  const { start, end } = range ?? { start: 0, end: size - 1 };
  return new Response(body(start, end), {
    status: range ? 206 : 200,
    headers: { ...headers, 'content-length': String(end - start + 1), ...(range && { 'content-range': `bytes ${start}-${end}/${size}` }) },
  });
}
export const serveBytes = (bytes: Uint8Array, type: string, rangeHeader: string | undefined) =>
  ranged(bytes.length, type, rangeHeader, (start, end) => bytes.slice(start, end + 1) as Uint8Array<ArrayBuffer>);
export const streamAudio = (track: Track, rangeHeader: string | undefined) =>
  ranged(sizeOf(track), 'audio/wav', rangeHeader, (start, end) => synthesize(track, start, end));

function synthesize(track: Track, start: number, end: number): ReadableStream<Uint8Array> {
  const { song } = songOf(track);
  const size = sizeOf(track);
  const barSize = song.barFrames * FRAME_BYTES;
  let at = start;
  return new ReadableStream<Uint8Array>({
    // Called only as fast as the player reads. The pause lets other requests in between bars.
    async pull(controller) {
      await new Promise((resolve) => setImmediate(resolve));
      const bar = Math.floor((at - HEADER) / barSize);
      const [bytes, offset] = at < HEADER ? [header(size - HEADER), at] : [barBytes(song, bar), at - HEADER - bar * barSize];
      const chunk = bytes.slice(offset, offset + end + 1 - at);
      at += chunk.length;
      controller.enqueue(chunk);
      if (at > end) controller.close();
    },
  }, { highWaterMark: 1 });
}
