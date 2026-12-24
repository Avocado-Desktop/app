import vm from 'node:vm';
import type { PlayerResponse } from '@sdui/innertube-types';
import { Innertube, Platform, Utils } from 'youtubei.js';

/**
 * Audio of real songs, through YouTube.js. Signed out, YouTube sends about the first minute of a song and answers
 * 403 to the rest, so that opening is fetched whole and served from memory as a file of its own.
 */
export interface Opening { bytes: Uint8Array; mimeType: string; response: PlayerResponse }

/** The part of YouTube's player script that signs stream addresses. A separate context, but not a sandbox. */
Platform.shim.eval = async (data, env) => {
  const calls = (['n', 'sig'] as const).filter((k) => env[k]).map((k) => `${k}: exportedVars.${k}Function(${JSON.stringify(env[k])})`);
  return vm.runInNewContext(`(function () { ${data.output}\nreturn { ${calls.join(', ')} }; })()`, {}, { timeout: 5000 });
};

let client: Promise<Innertube> | undefined;
const youtube = () => (client ??= Innertube.create().catch((error: unknown) => {
  client = undefined;
  throw error;
}));

const CHUNK = 256 * 1024;
/** Reads in order, as a player would, until the end or the first refusal. */
export async function readOpening(url: string, length: number): Promise<Uint8Array> {
  const chunks: Uint8Array[] = [];
  let at = 0;
  while (at < length) {
    const res = await fetch(`${url}&range=${at}-${Math.min(length, at + CHUNK) - 1}`, { signal: AbortSignal.timeout(15_000) }).catch(() => undefined);
    const chunk = res?.ok ? new Uint8Array(await res.arrayBuffer()) : undefined;
    if (!chunk?.length) break;
    chunks.push(chunk);
    at += chunk.length;
  }
  return new Uint8Array(Buffer.concat(chunks));
}

async function fetchOpening(videoId: string): Promise<Opening | PlayerResponse> {
  const yt = await youtube();
  const refuse = (reason = 'This song is not available.'): PlayerResponse => ({ playabilityStatus: { status: 'UNPLAYABLE', reason } });
  const info = await yt.getBasicInfo(videoId, { client: 'YTMUSIC' }).catch((error: unknown) => {
    // Thrown for removed videos; anything else is a failure to ask
    if (error instanceof Utils.InnertubeError && /unavailable/i.test(error.message)) return undefined;
    throw error;
  });
  if (!info) return refuse();
  if (info.playability_status?.status !== 'OK') return refuse(info.playability_status?.reason);
  const format = info.streaming_data?.adaptive_formats.filter((f) => f.has_audio && !f.has_video).sort((a, b) => b.bitrate - a.bitrate)[0];
  if (!format?.content_length) return refuse();
  const bytes = await readOpening(await format.decipher(yt.session.player), format.content_length);
  if (!bytes.length) return refuse('YouTube refused to send this song.');
  const { itag, mime_type: mimeType, bitrate, content_length: total, approx_duration_ms: duration, loudness_db: loudnessDb } = format;
  return {
    bytes, mimeType,
    response: {
      playabilityStatus: { status: 'OK' },
      streamingData: {
        expiresInSeconds: '21540',
        adaptiveFormats: [{
          itag, mimeType, bitrate, loudnessDb, url: `/videoplayback?id=${videoId}&itag=${itag}&source=youtube`,
          contentLength: String(bytes.length), approxDurationMs: String(duration),
          ...(bytes.length < total && { servedDurationMs: String(Math.floor((duration * bytes.length) / total)) }),
        }],
      },
      videoDetails: { videoId, title: info.basic_info.title, author: info.basic_info.author, lengthSeconds: String(Math.round(duration / 1000)) },
    },
  };
}

const MAX_SONGS = 12;
const songs = new Map<string, Promise<Opening | PlayerResponse>>();
/** An opening, or the response that says why there is none. */
export function openingOf(videoId: string): Promise<Opening | PlayerResponse> {
  const known = songs.get(videoId);
  if (known) return known;
  const song = fetchOpening(videoId);
  songs.set(videoId, song);
  if (songs.size > MAX_SONGS) songs.delete(songs.keys().next().value!);
  // Refusals may pass, so only audio is kept
  const forget = () => { if (songs.get(videoId) === song) songs.delete(videoId); };
  song.then((s) => { if (!('bytes' in s)) forget(); }, forget);
  return song;
}
