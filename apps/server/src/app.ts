import { Hono, type Context } from 'hono';
import type { ApiEndpoint, BrowseResponse, Source } from '@sdui/innertube-types';
import { coverSvg } from './art.ts';
import { fromFixtures } from './fixtures.ts';
import { album, artist, playlist } from './pages/collections.ts';
import { charts, explore, moodCategory, moodIndex, newReleases } from './pages/explore.ts';
import { guide } from './pages/guide.ts';
import { home, homeContinuation, type HomeToken } from './pages/home.ts';
import { next } from './pages/next.ts';
import { search, suggestions } from './pages/search.ts';
import { decodeToken } from './token.ts';

type Body = Record<string, unknown>;
const str = (v: unknown) => (typeof v === 'string' ? v : undefined);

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
  if (id.startsWith('VL')) return playlist(id.slice(2));
  if (id.startsWith('MPREb')) return album(id);
  if (id.startsWith('UC')) return artist(id);
  return undefined;
}

const catalog: Record<ApiEndpoint, (body: Body) => object | undefined> = {
  guide,
  browse,
  search: (b) => search(str(b.query) ?? '', str(b.params)),
  next: (b) => next({ videoId: str(b.videoId), playlistId: str(b.playlistId), params: str(b.params) }),
  'music/get_search_suggestions': (b) => suggestions(str(b.input) ?? ''),
};

const defaultSource: Source = process.env.SOURCE === 'fixtures' ? 'fixtures' : 'catalog';
const sourceOf = (c: Context): Source => {
  const header = c.req.header('x-source');
  return header === 'catalog' || header === 'fixtures' ? header : defaultSource;
};

export const app = new Hono();

for (const endpoint of Object.keys(catalog) as ApiEndpoint[]) {
  app.post(`/youtubei/v1/${endpoint}`, async (c) => {
    const parsed: unknown = await c.req.json().catch(() => undefined);
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
      return c.json({ error: { code: 400, message: 'Request body must be a JSON object.', status: 'INVALID_ARGUMENT' } }, 400);
    }
    const body = parsed as Body;
    const response = sourceOf(c) === 'fixtures' ? fromFixtures(endpoint, body) : catalog[endpoint](body);
    if (!response) {
      return c.json({ error: { code: 404, message: 'Requested entity was not found.', status: 'NOT_FOUND' } }, 404);
    }
    return c.json({ responseContext: { serviceTrackingParams: [] }, trackingParams: '', ...response });
  });
}

app.get('/img/:file{.+\\.svg}', (c) =>
  c.body(coverSvg(c.req.param('file').slice(0, -4)), 200, { 'content-type': 'image/svg+xml', 'cache-control': 'public, max-age=86400' }));
