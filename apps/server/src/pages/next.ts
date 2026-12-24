import type { NextResponse, Node, PlaylistPanel, QueueResponse, RendererNode, WatchEndpoint } from '@sdui/innertube-types';
import { SHUFFLE, browse, text, watch, watchPlaylist } from '../build/atoms.ts';
import { tab } from '../build/containers.ts';
import { queueItem, radioId } from '../build/items.ts';
import { MOODS, albumByPlaylistId, artistById, hash, trackById, tracks, type Mood, type Track } from '../catalog/seed.ts';
import { getPlaylist } from '../library.ts';
import { decodeToken, encodeToken } from '../token.ts';
import { lyricsId, relatedId } from './watch.ts';

const RADIO_PAGE = 20;
interface Queue { id: string; title: string; tracks: Track[]; radio: boolean }
type Filter = 'popular' | 'discover' | 'deep' | Mood;
export interface RadioToken { page: 'radio'; seed: string; round: number; filter?: Filter }

const plays = (t: Track) => parseInt(t.plays);
const overlap = (a: Track, b: Track) => a.artist.moods.filter((m) => b.artist.moods.includes(m)).length;

/** Every other track, most alike first; `salt` varies the order between rounds. */
export function related(track: Track, salt = ''): Track[] {
  const rank = new Map(tracks.map((t) => [t, overlap(track, t) * 1e10 - hash(salt + track.videoId + t.videoId)]));
  return tracks.filter((t) => t !== track && overlap(track, t) > 0).sort((a, b) => rank.get(b)! - rank.get(a)!);
}

const FILTERS: Record<string, (seed: Track) => (t: Track) => boolean> = {
  popular: () => (t) => plays(t) > 240,
  discover: (seed) => (t) => t.artist !== seed.artist,
  deep: () => (t) => plays(t) <= 240,
};
function radioTracks(seed: Track, round: number, filter?: Filter): Track[] {
  const keep = !filter ? () => true : filter in MOODS ? (t: Track) => t.artist.moods.includes(filter as Mood) : FILTERS[filter]?.(seed) ?? (() => true);
  const pool = filter && filter in MOODS ? tracks.filter((t) => t !== seed) : related(seed, String(round));
  return pool.filter(keep).slice(0, RADIO_PAGE);
}

/** The track a generated station grows from, for any of YouTube's `RD…` id prefixes. */
function seedOf(id: string): { track: Track; title: string } | undefined {
  const rest = id.replace(/^RD(AMVM|AMPL|EM)/, '');
  const artist = id.startsWith('RDEM') ? artistById.get(rest) : undefined;
  if (artist) return { track: tracks.find((t) => t.artist === artist)!, title: `${artist.name} Mix` };
  const list = id.startsWith('RDAMPL') ? listOf(rest) : undefined;
  if (list?.tracks.length) return { track: list.tracks.at(-1)!, title: `${list.title} Mix` };
  const track = id.startsWith('RDAMVM') ? trackById.get(rest) : undefined;
  return track && { track, title: `${track.title} Mix` };
}
function listOf(id: string): { title: string; tracks: Track[] } | undefined {
  const artist = id.startsWith('RDAO') ? artistById.get(id.slice(4)) : undefined;
  if (artist) return { title: artist.name, tracks: tracks.filter((t) => t.artist === artist) };
  return getPlaylist(id) ?? albumByPlaylistId.get(id);
}

function resolve(playlistId: string | undefined, videoId: string | undefined, filter?: Filter): Queue | undefined {
  const list = playlistId ? listOf(playlistId) : undefined;
  if (list) return list.tracks.length ? { id: playlistId!, title: list.title, tracks: list.tracks, radio: false } : undefined;
  const wanted = trackById.get(videoId ?? '');
  const id = playlistId && seedOf(playlistId) ? playlistId : wanted && radioId(wanted);
  const seed = id ? seedOf(id) : undefined;
  if (!id || !seed) return undefined;
  const first = wanted ?? seed.track;
  return { id, title: seed.title, tracks: [first, ...radioTracks(seed.track, 0, filter).filter((t) => t !== first)], radio: true };
}

function shuffled<T>(items: T[]): T[] {
  const copy = [...items];
  for (let i = copy.length - 1; i > 0; i--) {
    const j = Math.floor(Math.random() * (i + 1));
    [copy[i], copy[j]] = [copy[j]!, copy[i]!];
  }
  return copy;
}

const chipTitles: [title: string, filter?: Filter][] = [['All'], ['Popular', 'popular'], ['Discover', 'discover'], ['Deep cuts', 'deep'],
  ...(Object.keys(MOODS) as Mood[]).map((m): [string, Filter] => [MOODS[m].title, m])];
const radioChips = (id: string, selected?: Filter): Node<'chipCloudRenderer'> => ({ chipCloudRenderer: {
  chips: chipTitles.map(([title, filter]) => ({ chipCloudChipRenderer: {
    text: text(title), isSelected: filter === selected,
    navigationEndpoint: { queueUpdateCommand: { fetchContentsCommand: { watchEndpoint: { playlistId: id, params: encodeToken({ filter }) } } } },
  } })),
  horizontalScrollable: true,
} });
const more = (seed: string, round: number, filter?: Filter): PlaylistPanel['continuations'] =>
  [{ nextRadioContinuationData: { continuation: encodeToken({ page: 'radio', seed, round, ...(filter && { filter }) } satisfies RadioToken) } }];

export function next({ videoId, playlistId, params }: WatchEndpoint): NextResponse | undefined {
  const filter = params === SHUFFLE ? undefined : decodeToken<{ filter: Filter }>(params)?.filter;
  const queue = resolve(playlistId, videoId, filter);
  if (!queue) return undefined;
  const list = params === SHUFFLE ? shuffled(queue.tracks) : queue.tracks;
  const index = Math.max(0, list.findIndex((t) => t.videoId === videoId));
  const current = list[index]!;
  const automix: RendererNode = { automixPreviewVideoRenderer: { content: { automixPlaylistVideoRenderer: {
    navigationEndpoint: watchPlaylist(`RDAMVM${list.at(-1)!.videoId}`), automixMode: 'AUTOMIX_MODE_DEFAULT_ON',
  } } } };
  const lyrics = lyricsId(current);
  return {
    contents: { singleColumnMusicWatchNextResultsRenderer: { tabbedRenderer: { watchNextTabbedResultsRenderer: { tabs: [
      { tabRenderer: { title: 'Up next', selected: true, content: { musicQueueRenderer: {
        header: { musicQueueHeaderRenderer: {
          title: text('Playing from'), subtitle: text(queue.title),
          buttons: [{ chipCloudChipRenderer: { text: text('Save'), icon: { iconType: 'ADD_TO_PLAYLIST' }, navigationEndpoint: { saveQueueToPlaylistCommand: {} } } }],
        } },
        ...(queue.radio && { subHeaderChipCloud: radioChips(queue.id, filter) }),
        content: { playlistPanelRenderer: {
          playlistId: queue.id, isInfinite: queue.radio,
          contents: [...list.map((t, i) => queueItem(t, queue.id, i, i === index)), ...(queue.radio ? [] : [automix])],
          ...(queue.radio && { continuations: more(queue.id, 1, filter) }),
        } },
      } } } },
      { tabRenderer: { title: 'Lyrics', ...(lyrics ? { endpoint: browse(lyrics) } : { unselectable: true }) } },
      { tabRenderer: { title: 'Related', endpoint: browse(relatedId(current)) } },
    ] } } } },
    currentVideoEndpoint: watch(current.videoId, queue.id),
  };
}

export function radioContinuation({ seed: id = '', round = 1, filter }: Partial<RadioToken>): Partial<NextResponse> | undefined {
  const seed = seedOf(id);
  if (!seed) return undefined;
  return { continuationContents: { playlistPanelContinuation: {
    playlistId: id, isInfinite: true, continuations: more(id, round + 1, filter),
    contents: radioTracks(seed.track, round, filter).map((t, i) => queueItem(t, id, i, false)),
  } } };
}

/** Queue rows for “Play next” and “Add to queue”. */
export function getQueue(videoIds: string[], playlistId?: string): QueueResponse | undefined {
  const list = playlistId ? listOf(playlistId)?.tracks : videoIds.map((id) => trackById.get(id)).filter((t): t is Track => !!t);
  if (!list?.length) return undefined;
  return { queueDatas: list.map((t, i) => ({ content: queueItem(t, playlistId ?? radioId(t), i, false) })) };
}
