import { beforeEach, expect, test } from 'vitest';
import { Parser } from 'youtubei.js';
import { app } from '../src/app.ts';
import { albums, artists, playlists, tracks } from '../src/catalog/seed.ts';
import { findFixture, type Fixture } from '../src/fixtures.ts';
import { decodeToken, encodeToken } from '../src/token.ts';

async function post(endpoint: string, body: unknown, source = 'catalog') {
  const res = await app.request(`/youtubei/v1/${endpoint}`, {
    method: 'POST', headers: { 'content-type': 'application/json', 'x-source': source }, body: JSON.stringify(body),
  });
  return { status: res.status, json: (await res.json()) as any };
}
const sections = (json: any) => json.contents.singleColumnBrowseResultsRenderer.tabs[0].tabRenderer.content.sectionListRenderer;

const parserErrors: string[] = [];
beforeEach(() => {
  parserErrors.length = 0;
  Parser.setParserErrorHandler((e) => parserErrors.push(`${e.error_type}: ${'classname' in e ? e.classname : ''} ${'error' in e ? String(e.error) : ''}`));
});

test.each([
  ['guide', {}],
  ['browse', { browseId: 'FEmusic_home' }],
  ['browse', { browseId: 'FEmusic_explore' }],
  ['browse', { browseId: 'FEmusic_new_releases' }],
  ['browse', { browseId: 'FEmusic_charts' }],
  ['browse', { browseId: 'FEmusic_moods_and_genres' }],
  ['browse', { browseId: 'FEmusic_moods_and_genres_category', params: encodeToken({ mood: 'rain' }) }],
  ['browse', { browseId: `VL${playlists[0]!.id}` }],
  ['browse', { browseId: albums[0]!.id }],
  ['browse', { browseId: artists[0]!.id }],
  ['browse', { continuation: encodeToken({ page: 'home', offset: 3 }) }],
  ['search', { query: 'gantry' }],
  ['search', { query: 'nothing matches this' }],
  ['music/get_search_suggestions', { input: 'ga' }],
  ['next', { playlistId: playlists[0]!.id }],
])('YouTube.js parses our %s response for %o without complaint', async (endpoint, body) => {
  const { status, json } = await post(endpoint, body);
  expect(status).toBe(200);
  Parser.parseResponse(json);
  expect(parserErrors).toEqual([]);
});

test('home pages through continuations to the end without repeating a shelf', async () => {
  const titles: string[] = [];
  const collect = (list: any[]) => titles.push(...list.map((s) => s.musicCarouselShelfRenderer.header.musicCarouselShelfBasicHeaderRenderer.title.runs[0].text));
  let { json } = await post('browse', { browseId: 'FEmusic_home' });
  let page = sections(json);
  let requests = 1;
  for (;;) {
    collect(page.contents);
    const continuation = page.continuations?.[0].nextContinuationData.continuation;
    if (!continuation) break;
    expect(++requests).toBeLessThan(10);
    page = (await post('browse', { continuation })).json.continuationContents.sectionListContinuation;
  }
  expect(requests).toBeGreaterThan(1);
  expect(new Set(titles).size).toBe(titles.length);
});

test('a home chip filters the page and offers a way back', async () => {
  const chipsOf = (json: any) => sections(json).header.chipCloudRenderer.chips.map((c: any) => c.chipCloudChipRenderer);
  const plain = (await post('browse', { browseId: 'FEmusic_home' })).json;
  const chip = chipsOf(plain)[0];
  const filtered = (await post('browse', chip.navigationEndpoint.browseEndpoint)).json;
  expect(chipsOf(filtered)[0]).toMatchObject({ isSelected: true, onDeselectedCommand: { browseEndpoint: { browseId: 'FEmusic_home' } } });
  expect(sections(filtered).contents).not.toEqual(sections(plain).contents);
});

test('every link on every catalog page resolves', async () => {
  const seen = new Set<string>();
  const pending: [string, any][] = [['guide', {}], ['browse', { browseId: 'FEmusic_home' }]];
  const failures: string[] = [];
  const walk = (node: any): void => {
    if (!node || typeof node !== 'object') return;
    for (const [key, value] of Object.entries<any>(node)) {
      if (key === 'browseEndpoint') pending.push(['browse', { browseId: value.browseId, params: value.params }]);
      else if (key === 'nextContinuationData') pending.push(['browse', { continuation: value.continuation }]);
      else if (key === 'watchEndpoint' || key === 'watchPlaylistEndpoint') pending.push(['next', value]);
      else if (key === 'searchEndpoint') pending.push(['search', value]);
      else walk(value);
    }
  };
  while (pending.length) {
    const [endpoint, body] = pending.pop()!;
    const key = endpoint + JSON.stringify(body);
    if (seen.has(key)) continue;
    seen.add(key);
    const { status, json } = await post(endpoint, body);
    if (status !== 200) failures.push(key);
    else walk(json);
  }
  expect(failures).toEqual([]);
  expect(seen.size).toBeGreaterThan(100);
});

test('next selects the requested track inside its playlist', async () => {
  const list = playlists[0]!;
  const wanted = list.tracks[2]!;
  const { json } = await post('next', { videoId: wanted.videoId, playlistId: list.id });
  const panel = json.contents.singleColumnMusicWatchNextResultsRenderer.tabbedRenderer.watchNextTabbedResultsRenderer.tabs[0]
    .tabRenderer.content.musicQueueRenderer.content.playlistPanelRenderer;
  const selected = panel.contents.filter((c: any) => c.playlistPanelVideoRenderer.selected);
  expect(selected).toHaveLength(1);
  expect(selected[0].playlistPanelVideoRenderer.videoId).toBe(wanted.videoId);
  expect(panel.contents).toHaveLength(list.tracks.length);
});

test('catalog ids are unique', () => {
  expect(new Set(tracks.map((t) => t.videoId)).size).toBe(tracks.length);
  expect(new Set(albums.map((a) => a.id)).size).toBe(albums.length);
});

test('bad input gets InnerTube-style errors', async () => {
  expect((await post('browse', { browseId: 'UCnobody' })).json.error.code).toBe(404);
  expect((await post('browse', { continuation: '%%%' })).status).toBe(404);
  expect((await post('browse', [])).status).toBe(400);
});

test('tokens round-trip and reject junk', () => {
  expect(decodeToken(encodeToken({ page: 'home', offset: 3 }))).toEqual({ page: 'home', offset: 3 });
  expect(decodeToken('not json')).toBeUndefined();
});

test('fixture matching respects params only where they select content', () => {
  const fixtures: Fixture[] = [
    { endpoint: 'browse', match: { browseId: 'FEmusic_home' }, response: { is: 'home' } },
    { endpoint: 'browse', match: { browseId: 'VLX' }, response: { is: 'playlist' } },
    { endpoint: 'search', match: { query: 'daft punk' }, response: { is: 'search' } },
  ];
  expect(findFixture(fixtures, 'browse', { browseId: 'FEmusic_home' })).toEqual({ is: 'home' });
  expect(findFixture(fixtures, 'browse', { browseId: 'FEmusic_home', params: 'chip' })).toBeUndefined();
  expect(findFixture(fixtures, 'browse', { browseId: 'VLX', params: 'hint' })).toEqual({ is: 'playlist' });
  expect(findFixture(fixtures, 'search', { query: ' Daft Punk ' })).toEqual({ is: 'search' });
});

test('an uncaptured fixture request says what is missing', async () => {
  const { status, json } = await post('browse', { browseId: 'VLmissing' }, 'fixtures');
  expect(status).toBe(200);
  expect(JSON.stringify(json)).toContain('Not captured: browse');
});
