import type { NextResponse, WatchEndpoint } from '@sdui/innertube-types';
import { SHUFFLE, text, watch } from '../build/atoms.ts';
import { tab } from '../build/containers.ts';
import { queueItem, radioId } from '../build/items.ts';
import { albumByPlaylistId, artistById, hash, playlistById, trackById, tracks, type Track } from '../catalog/seed.ts';

interface Queue { id: string; title: string; tracks: Track[] }

function radio(track: Track): Queue {
  const related = tracks
    .filter((t) => t !== track && t.artist.moods.some((m) => track.artist.moods.includes(m)))
    .sort((a, b) => hash(track.videoId + a.videoId) - hash(track.videoId + b.videoId));
  return { id: radioId(track), title: `${track.title} radio`, tracks: [track, ...related.slice(0, 19)] };
}

function resolve(playlistId: string | undefined, videoId: string | undefined): Queue | undefined {
  const id = playlistId ?? '';
  const playlist = playlistById.get(id);
  if (playlist) return { id, title: playlist.title, tracks: playlist.tracks };
  const album = albumByPlaylistId.get(id);
  if (album) return { id, title: album.title, tracks: album.tracks };
  const artist = artistById.get(id.replace(/^RD(AO|EM)/, ''));
  if (artist) {
    const own = tracks.filter((t) => t.artist === artist);
    // RDAO is the artist's own songs, RDEM a mix that wanders to similar artists
    return id.startsWith('RDEM') ? { ...radio(own[0]!), id, title: `${artist.name} mix` } : { id, title: artist.name, tracks: own };
  }
  const seed = trackById.get(id.replace(/^RDAMVM/, '')) ?? trackById.get(videoId ?? '');
  return seed && radio(seed);
}

function shuffled<T>(items: T[]): T[] {
  const copy = [...items];
  for (let i = copy.length - 1; i > 0; i--) {
    const j = Math.floor(Math.random() * (i + 1));
    [copy[i], copy[j]] = [copy[j]!, copy[i]!];
  }
  return copy;
}

export function next({ videoId, playlistId, params }: WatchEndpoint): NextResponse | undefined {
  const queue = resolve(playlistId, videoId);
  if (!queue) return undefined;
  const list = params === SHUFFLE ? shuffled(queue.tracks) : queue.tracks;
  const index = Math.max(0, list.findIndex((t) => t.videoId === videoId));
  return {
    contents: { singleColumnMusicWatchNextResultsRenderer: { tabbedRenderer: { watchNextTabbedResultsRenderer: { tabs: [{
      ...tab({ musicQueueRenderer: {
        header: { musicQueueHeaderRenderer: { title: text('Playing from'), subtitle: text(queue.title) } },
        content: { playlistPanelRenderer: {
          playlistId: queue.id, isInfinite: false, contents: list.map((t, i) => queueItem(t, queue.id, i, i === index)),
        } },
      } }),
    }] } } } },
    currentVideoEndpoint: watch(list[index]!.videoId, queue.id),
  };
}
