import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { Parser } from 'youtubei.js';
import { app } from '../src/app.ts';
import { albums, artists, playlists, tracks } from '../src/catalog/seed.ts';
import { resetLibrary } from '../src/library.ts';
import { findFixture, type Fixture } from '../src/fixtures.ts';
import { parseSession } from '../src/live.ts';
import { readOpening } from '../src/youtube-audio.ts';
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
  resetLibrary();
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
  ['next', { videoId: tracks[0]!.videoId }],
  ['browse', { browseId: 'FEmusic_library_landing' }],
  ['browse', { browseId: `MPLYt_${tracks[0]!.videoId}` }],
  ['browse', { browseId: `MPTRt_${tracks[0]!.videoId}` }],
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
    // Stations lead to more stations without end, so from a queue only follow its lyrics and related tabs
    else walk(endpoint === 'next' ? json.contents.singleColumnMusicWatchNextResultsRenderer.tabbedRenderer.watchNextTabbedResultsRenderer.tabs.slice(1) : json);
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
  const selected = panel.contents.filter((c: any) => c.playlistPanelVideoRenderer?.selected);
  expect(selected).toHaveLength(1);
  expect(selected[0].playlistPanelVideoRenderer.videoId).toBe(wanted.videoId);
  expect(panel.contents).toHaveLength(list.tracks.length + 1); // the songs, then the autoplay preview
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

const queueOf = (json: any) => json.contents.singleColumnMusicWatchNextResultsRenderer.tabbedRenderer.watchNextTabbedResultsRenderer.tabs[0].tabRenderer.content.musicQueueRenderer;

test('a radio keeps going through its continuations', async () => {
  let panel = queueOf((await post('next', { videoId: tracks[0]!.videoId })).json).content.playlistPanelRenderer;
  expect(panel.isInfinite).toBe(true);
  for (let i = 0; i < 4; i++) {
    const { json } = await post('next', { continuation: panel.continuations[0].nextRadioContinuationData.continuation });
    panel = json.continuationContents.playlistPanelContinuation;
    expect(panel.contents.length).toBeGreaterThan(5);
  }
});

test('every vocal track has lyrics and every lyric has a track', async () => {
  const { LYRICS } = await import('../src/catalog/lyrics.ts');
  const titles = new Set(tracks.map((t) => t.title));
  expect(Object.keys(LYRICS).filter((t) => !titles.has(t))).toEqual([]);
  const vocal = ['The Night Porters', 'Mira Okonedo', 'Lucía Ferrán', 'Harrow & Vane'];
  expect(tracks.filter((t) => vocal.includes(t.artist.name) && !LYRICS[t.title]).map((t) => t.title)).toEqual([]);
});

test('liking, saving and subscribing show up in the library', async () => {
  const videoId = tracks[3]!.videoId;
  await post('like/like', { target: { videoId } });
  await post('like/like', { target: { playlistId: albums[0]!.playlistId } });
  await post('subscription/subscribe', { channelIds: [artists[0]!.id] });
  const landing = JSON.stringify((await post('browse', { browseId: 'FEmusic_library_landing' })).json);
  for (const name of ['Liked Music', albums[0]!.title, artists[0]!.name]) expect(landing).toContain(name);
  expect(JSON.stringify((await post('browse', { browseId: 'VLLM' })).json)).toContain(videoId);
  await post('like/removelike', { target: { videoId } });
  expect(JSON.stringify((await post('browse', { browseId: 'VLLM' })).json)).not.toContain(videoId);
  expect((await post('like/like', { target: { videoId: 'nope' } })).status).toBe(404);
});

test('a playlist can be created, filled, renamed, played and deleted', async () => {
  const [a, b] = tracks as [typeof tracks[0], typeof tracks[0]];
  const { playlistId } = (await post('playlist/create', { title: 'Mine', videoIds: [a.videoId] })).json;
  await post('browse/edit_playlist', { playlistId, actions: [
    { action: 'ACTION_ADD_VIDEO', addedVideoId: b.videoId }, { action: 'ACTION_ADD_VIDEO', addedVideoId: b.videoId },
    { action: 'ACTION_SET_PLAYLIST_NAME', playlistName: 'Renamed' }, { action: 'ACTION_ADD_VIDEO' }, null,
  ] });
  expect(JSON.stringify((await post('guide', {})).json)).toContain('Renamed');
  expect(queueOf((await post('next', { playlistId })).json).content.playlistPanelRenderer.contents).toHaveLength(3);
  expect((await post('playlist/delete', { playlistId })).status).toBe(200);
  expect((await post('browse', { browseId: `VL${playlistId}` })).status).toBe(404);
  expect((await post('playlist/create', { title: '  ' })).status).toBe(404);
  expect((await post('browse/edit_playlist', { playlistId: playlists[0]!.id, actions: [] })).status).toBe(404);
});

const DEVICE = [...Array(13).fill(null), 'visitor', 'agent', 67, '1.20260102.03.00'];
const BOOT = `)]}'\n\n${JSON.stringify([['yt.sw.adr', null, [[DEVICE]]]])}`;
afterEach(() => { vi.unstubAllGlobals(); });

test('live mode finds the client version in the site’s own data', () => {
  expect(parseSession(BOOT)).toEqual({ version: '1.20260102.03.00', visitorData: 'visitor' });
  expect(() => parseSession(`)]}'\n[["yt.sw.adr",null,[[[]]]]]`)).toThrow('changed shape');
});

test('live mode forwards reads as the web client and never sends cookies or writes', async () => {
  const calls: [string, RequestInit][] = [];
  vi.stubGlobal('fetch', async (url: string, init: RequestInit) => {
    calls.push([url, init]);
    return url.endsWith('sw.js_data') ? new Response(BOOT) : Response.json({ contents: 'real' });
  });
  const res = await app.request('/youtubei/v1/browse', {
    method: 'POST', headers: { 'x-source': 'live', cookie: 'SID=secret', 'user-agent': 'UA' }, body: JSON.stringify({ context: { client: { clientName: 'local' } }, browseId: 'VLX' }),
  });
  expect(await res.json()).toEqual({ contents: 'real' });
  const [url, init] = calls.at(-1)!;
  expect(url).toBe('https://music.youtube.com/youtubei/v1/browse?prettyPrint=false');
  expect(JSON.parse(init.body as string)).toMatchObject({ browseId: 'VLX', context: { client: { clientName: 'WEB_REMIX', clientVersion: '1.20260102.03.00' } } });
  expect(JSON.stringify(calls)).not.toContain('secret');
  const sent = calls.length;
  expect((await post('like/like', { target: { videoId: 'x' } }, 'live')).status).toBe(401);
  expect(calls.length).toBe(sent);
});

test('a catalog song has audio, and any part of it matches the whole', async () => {
  const track = tracks[0]!;
  const { json } = await post('player', { videoId: track.videoId });
  const format = json.streamingData.adaptiveFormats[0];
  const size = Number(format.contentLength);
  const get = (range: string) => app.request(format.url, { headers: { range } });
  const bytes = async (range: string) => Buffer.from(await (await get(range)).arrayBuffer());

  const start = await bytes('bytes=0-1999999');
  expect(start.toString('latin1', 0, 4) + start.toString('latin1', 8, 12)).toBe('RIFFWAVE');
  expect(start.readUInt32LE(40)).toBe(size - 44);
  expect(start.subarray(44).some((b) => b !== 0)).toBe(true);
  // Odd offsets, across several bars
  expect((await bytes('bytes=700001-1500002')).equals(start.subarray(700001, 1500003))).toBe(true);
  const tail = await get('bytes=-10');
  expect([tail.status, tail.headers.get('content-range')]).toEqual([206, `bytes ${size - 10}-${size - 1}/${size}`]);
  expect((await get(`bytes=${size}-`)).status).toBe(416);
});

test('a real song is read in order up to where YouTube refuses', async () => {
  const asked: string[] = [];
  vi.stubGlobal('fetch', async (url: string) => {
    const [from, to] = new URL(url).searchParams.get('range')!.split('-').map(Number) as [number, number];
    asked.push(`${from}-${to}`);
    return from >= 524288 ? new Response(null, { status: 403 }) : new Response(new Uint8Array(to - from + 1));
  });
  expect((await readOpening('https://media.test/a?x=1', 1_000_000)).length).toBe(524288);
  expect(asked).toEqual(['0-262143', '262144-524287', '524288-786431']);
  asked.length = 0;
  expect((await readOpening('https://media.test/a?x=1', 300_000)).length).toBe(300_000);
  expect(asked).toEqual(['0-262143', '262144-299999']);
});
