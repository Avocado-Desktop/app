import type { PlayerResponse } from '@sdui/innertube-types';
import { BITRATE, loudnessOf, sizeOf } from '../audio/stream.ts';
import { RATE } from '../audio/synth.ts';
import { thumbnails } from '../build/atoms.ts';
import { trackById } from '../catalog/seed.ts';

/** A song of the catalog, with the address of its audio like the real response has. */
export function player(videoId: string): PlayerResponse | undefined {
  const track = trackById.get(videoId);
  if (!track) return undefined;
  const loudnessDb = loudnessOf(track);
  return {
    playabilityStatus: { status: 'OK' },
    streamingData: {
      expiresInSeconds: '21540',
      adaptiveFormats: [{
        itag: 1, // PCM has no itag of its own
        url: `/videoplayback?id=${encodeURIComponent(videoId)}&itag=1&source=avocado`,
        mimeType: 'audio/wav; codecs="1"', bitrate: BITRATE, contentLength: String(sizeOf(track)), approxDurationMs: String(track.seconds * 1000),
        audioQuality: 'AUDIO_QUALITY_MEDIUM', audioSampleRate: String(RATE), audioChannels: 2, loudnessDb,
      }],
    },
    playerConfig: { audioConfig: { loudnessDb } },
    videoDetails: { videoId, title: track.title, lengthSeconds: String(track.seconds), author: track.artist.name, thumbnail: thumbnails(track.album.id) },
  };
}
