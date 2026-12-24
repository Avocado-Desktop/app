/**
 * Records real, logged-out YouTube Music responses into fixtures/captured.json, using YouTube.js for the
 * session and transport. Usage: pnpm capture [search query]
 */
import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname } from 'node:path';
import { Innertube } from 'youtubei.js';
import type { ApiEndpoint } from '@sdui/innertube-types';
import { FIXTURES_PATH, type Fixture } from '../src/fixtures.ts';

const query = process.argv.slice(2).join(' ') || 'daft punk';
const yt = await Innertube.create({ retrieve_player: false });
const fixtures: Fixture[] = [];

/** Tracking and session data: large, useless offline, and tied to the recording session. */
const DROP = /^(trackingParams|clickTrackingParams|responseContext|loggingContext|frameworkUpdates|videoReporting)$/;
function clean(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(clean);
  if (!value || typeof value !== 'object') return value;
  return Object.fromEntries(Object.entries(value).filter(([k]) => !DROP.test(k)).map(([k, v]) => [k, clean(v)]));
}
/** First value found under `key`, depth first. */
function first(value: unknown, key: string, accept: (v: any) => boolean = () => true): any {
  if (!value || typeof value !== 'object') return undefined;
  for (const [k, v] of Object.entries(value)) {
    if (k === key && accept(v)) return v;
    const nested = first(v, key, accept);
    if (nested !== undefined) return nested;
  }
  return undefined;
}

async function record(endpoint: ApiEndpoint, match: Record<string, string>): Promise<object | undefined> {
  try {
    const { data } = await yt.actions.execute(`/${endpoint}`, { ...match, client: 'YTMUSIC' });
    fixtures.push({ endpoint, match, response: clean(data) as object });
    console.log(`✓ ${endpoint} ${JSON.stringify(match).slice(0, 90)}`);
    return data;
  } catch (error) {
    console.error(`✗ ${endpoint} ${JSON.stringify(match).slice(0, 90)}: ${String(error)}`);
    return undefined;
  }
}

await record('guide', {});
const home = await record('browse', { browseId: 'FEmusic_home' });
const continuation = first(home, 'nextContinuationData')?.continuation;
if (continuation) await record('browse', { continuation });
await record('browse', { browseId: 'FEmusic_explore' });
await record('music/get_search_suggestions', { input: query.split(' ')[0]! });
const results = await record('search', { query });

const byPrefix = (prefix: string) => (v: any) => String(v?.browseId).startsWith(prefix);
const playlistId = first(home, 'browseEndpoint', byPrefix('VL'))?.browseId as string | undefined;
if (playlistId) {
  await record('browse', { browseId: playlistId });
  const queue = await record('next', { playlistId: playlistId.slice(2) });
  const videoId = first(queue, 'playlistPanelVideoRenderer')?.videoId as string | undefined;
  if (videoId) {
    // The same song as an endless mix, with the lazy tabs of its player page
    const radio = await record('next', { videoId, playlistId: `RDAMVM${videoId}` });
    const more = first(radio, 'nextRadioContinuationData')?.continuation;
    if (more) await record('next', { continuation: more });
    for (const response of [queue, radio]) for (const prefix of ['MPLYt', 'MPTRt']) {
      const browseId = first(response, 'browseEndpoint', byPrefix(prefix))?.browseId;
      if (browseId && !fixtures.some((f) => f.match.browseId === browseId)) await record('browse', { browseId });
    }
  }
}
for (const browseId of ['FEmusic_new_releases', 'FEmusic_charts', 'FEmusic_moods_and_genres']) await record('browse', { browseId });
for (const prefix of ['UC', 'MPREb']) {
  const browseId = first(results, 'browseEndpoint', byPrefix(prefix))?.browseId;
  if (browseId) await record('browse', { browseId });
}

if (!fixtures.length) throw new Error('Nothing was captured; the existing fixtures were left alone.');
mkdirSync(dirname(FIXTURES_PATH), { recursive: true });
writeFileSync(FIXTURES_PATH, JSON.stringify(fixtures));
console.log(`Wrote ${fixtures.length} responses to ${FIXTURES_PATH}`);
