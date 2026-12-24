import { Hono, type Context } from 'hono';
import type { ContentfulStatusCode } from 'hono/utils/http-status';
import { isSource, type ApiEndpoint, type BrowseResponse, type LikeStatus, type LikeTarget, type PlaylistAction, type Source } from '@sdui/innertube-types';
import { coverSvg } from './art.ts';
import { fromFixtures } from './fixtures.ts';
import { fromLive } from './live.ts';
import { album, artist, playlist } from './pages/collections.ts';
import { charts, explore, moodCategory, moodIndex, newReleases } from './pages/explore.ts';
import { guide } from './pages/guide.ts';
import { home, homeContinuation, type HomeToken } from './pages/home.ts';
import { createPlaylist, deletePlaylist, editPlaylist, rate, subscribe } from './library.ts';
import { addToPlaylistOptions, sharePanel } from './pages/actions.ts';
import { LANDING, library } from './pages/library.ts';
import { getQueue, next, radioContinuation, type RadioToken } from './pages/next.ts';
import { serveBytes, streamAudio } from './audio/stream.ts';
import { trackById } from './catalog/seed.ts';
import { player } from './pages/player.ts';
import { lyrics, relatedPage } from './pages/watch.ts';
import { search, suggestions } from './pages/search.ts';
import { decodeToken } from './token.ts';
import { openingOf } from './youtube-audio.ts';

type Body = Record<string, unknown>;
const str = (v: unknown) => (typeof v === 'string' ? v : undefined);
const strs = (v: unknown) => (Array.isArray(v) ? v.filter((x) => typeof x === 'string') : []);
const target = (v: unknown): LikeTarget => {
  const t = (v && typeof v === 'object' ? v : {}) as Body;
  return { videoId: str(t.videoId), playlistId: str(t.playlistId) };
};
const done = (ok: boolean) => (ok ? { status: 'STATUS_SUCCEEDED' } : undefined);
const rateAs = (status: LikeStatus) => (b: Body) => done(rate(target(b.target), status));

/** Drops malformed edits instead of trusting the client's JSON. */
function playlistActions(value: unknown): PlaylistAction[] {
  const fields: Record<string, string> = {
    ACTION_ADD_VIDEO: 'addedVideoId', ACTION_REMOVE_VIDEO: 'removedVideoId',
    ACTION_SET_PLAYLIST_NAME: 'playlistName', ACTION_SET_PLAYLIST_DESCRIPTION: 'playlistDescription',
  };
  return (Array.isArray(value) ? value : []).filter((a): a is PlaylistAction => {
    const field = fields[String((a as Body | null)?.action)];
    return !!field && typeof (a as Body)[field] === 'string';
  });
}

function browse(body: Body): BrowseResponse | undefined {
  const token = str(body.continuation);
  if (token) {
    const decoded = decodeToken<HomeToken>(token);
    return decoded?.page === 'home' ? homeContinuation(decoded) : undefined;
  }
  const id = str(body.browseId) ?? '';
  const params = str(body.params);
  switch (id) {
    case 'FEmusic_home': return home(params);
    case 'FEmusic_explore': return explore();
    case 'FEmusic_new_releases': return newReleases();
    case 'FEmusic_charts': return charts();
    case 'FEmusic_moods_and_genres': return moodIndex();
    case 'FEmusic_moods_and_genres_category': return moodCategory(params);
  }
  if (id === LANDING || id.startsWith('FEmusic_li')) return library(id);
  if (id.startsWith('MPLYt_')) return lyrics(id.slice(6));
  if (id.startsWith('MPTRt_')) return relatedPage(id.slice(6));
  if (id.startsWith('VL')) return playlist(id.slice(2));
  if (id.startsWith('MPREb')) return album(id);
  if (id.startsWith('UC')) return artist(id);
  return undefined;
}

const continueRadio = (token: string) => {
  const decoded = decodeToken<RadioToken>(token);
  return decoded?.page === 'radio' ? radioContinuation(decoded) : undefined;
};

const catalog: Record<ApiEndpoint, (body: Body, c: Context) => object | undefined> = {
  guide,
  browse,
  search: (b) => search(str(b.query) ?? '', str(b.params)),
  next: (b) => (str(b.continuation) ? continueRadio(str(b.continuation)!) : next({ videoId: str(b.videoId), playlistId: str(b.playlistId), params: str(b.params) })),
  player: (b) => player(str(b.videoId) ?? ''),
  'music/get_search_suggestions': (b) => suggestions(str(b.input) ?? ''),
  'music/get_queue': (b) => getQueue(strs(b.videoIds), str(b.playlistId)),
  'like/like': rateAs('LIKE'),
  'like/dislike': rateAs('DISLIKE'),
  'like/removelike': rateAs('INDIFFERENT'),
  'subscription/subscribe': (b) => done(subscribe(strs(b.channelIds), true)),
  'subscription/unsubscribe': (b) => done(subscribe(strs(b.channelIds), false)),
  'playlist/get_add_to_playlist': (b) => addToPlaylistOptions(target(b)),
  'playlist/create': (b) => {
    const playlistId = createPlaylist(str(b.title) ?? '', str(b.description), strs(b.videoIds));
    return playlistId ? { status: 'STATUS_SUCCEEDED', playlistId } : undefined;
  },
  'playlist/delete': (b) => done(deletePlaylist(str(b.playlistId) ?? '')),
  'browse/edit_playlist': (b) => done(editPlaylist(str(b.playlistId) ?? '', playlistActions(b.actions))),
  'share/get_share_panel': (b, c) => sharePanel(str(b.serializedSharedEntity) ?? '', c.req.header('origin') ?? new URL(c.req.url).origin),
};

const defaultSource: Source = isSource(process.env.SOURCE) ? process.env.SOURCE : 'catalog';
const sourceOf = (c: Context): Source => {
  const header = c.req.header('x-source');
  return isSource(header) ? header : defaultSource;
};

const VIDEO_ID = /^[\w-]{11}$/;

export const app = new Hono();

for (const endpoint of Object.keys(catalog) as ApiEndpoint[]) {
  app.post(`/youtubei/v1/${endpoint}`, async (c) => {
    const parsed: unknown = await c.req.json().catch(() => undefined);
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
      return c.json({ error: { code: 400, message: 'Request body must be a JSON object.', status: 'INVALID_ARGUMENT' } }, 400);
    }
    const body = parsed as Body;
    const source = sourceOf(c);
    if (endpoint === 'player' && source !== 'catalog') {
      const videoId = str(body.videoId) ?? '';
      if (!VIDEO_ID.test(videoId)) return c.json({ error: { code: 400, message: 'Not a video id.', status: 'INVALID_ARGUMENT' } }, 400);
      try {
        const song = await openingOf(videoId);
        return c.json('bytes' in song ? song.response : song);
      } catch (error) {
        console.error('YouTube audio:', error);
        return c.json({ error: { code: 502, message: 'YouTube could not be reached for this song.', status: 'UNAVAILABLE' } }, 502);
      }
    }
    if (source === 'live') {
      const { status, json } = await fromLive(endpoint, body, c.req.header('user-agent') ?? '');
      return c.json(json, status as ContentfulStatusCode);
    }
    const fixtures = source === 'fixtures';
    const response = fixtures ? fromFixtures(endpoint, body) : catalog[endpoint](body, c);
    if (!response) {
      return c.json({ error: { code: 404, message: fixtures ? 'That was not recorded. Fixtures only replay a few captured pages.' : 'Requested entity was not found.', status: 'NOT_FOUND' } }, 404);
    }
    return c.json({ responseContext: { serviceTrackingParams: [] }, trackingParams: '', ...response });
  });
}

app.get('/videoplayback', async (c) => {
  const id = c.req.query('id') ?? '';
  if (c.req.query('source') === 'youtube') {
    const song = VIDEO_ID.test(id) ? await openingOf(id).catch(() => undefined) : undefined;
    return song && 'bytes' in song ? serveBytes(song.bytes, song.mimeType, c.req.header('range')) : c.body(null, 404);
  }
  const track = trackById.get(id);
  return track ? streamAudio(track, c.req.header('range')) : c.body(null, 404);
});
app.get('/img/:file{.+\\.svg}', (c) =>
  c.body(coverSvg(c.req.param('file').slice(0, -4)), 200, { 'content-type': 'image/svg+xml', 'cache-control': 'public, max-age=86400' }));
