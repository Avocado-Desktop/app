import { existsSync, readFileSync, statSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import type { ApiEndpoint, BrowseResponse } from '@sdui/innertube-types';
import { text } from './build/atoms.ts';
import { message, sectionList, tab } from './build/containers.ts';

/** One recorded exchange. `match` holds the request fields that identify it. */
export interface Fixture { endpoint: ApiEndpoint; match: Record<string, string>; response: object }

export const FIXTURES_PATH = fileURLToPath(new URL('../fixtures/captured.json', import.meta.url));

let cache: { mtime: number; fixtures: Fixture[] } | undefined;
function load(): Fixture[] {
  if (!existsSync(FIXTURES_PATH)) return [];
  const mtime = statSync(FIXTURES_PATH).mtimeMs;
  if (cache?.mtime !== mtime) cache = { mtime, fixtures: JSON.parse(readFileSync(FIXTURES_PATH, 'utf8')) as Fixture[] };
  return cache.fixtures;
}

const norm = (v: unknown) => String(v ?? '').trim().toLowerCase();

export function findFixture(fixtures: Fixture[], endpoint: ApiEndpoint, body: Record<string, unknown>): object | undefined {
  // `params` on home, category and search requests selects different content. Elsewhere it is only a hint.
  const strict = endpoint === 'search' || (endpoint === 'browse' && norm(body.browseId).startsWith('femusic_'));
  return fixtures.find((f) =>
    f.endpoint === endpoint &&
    Object.entries(f.match).every(([k, v]) => norm(body[k]) === norm(v)) &&
    (!strict || norm(body.params) === norm(f.match.params)))?.response;
}

export function fromFixtures(endpoint: ApiEndpoint, body: Record<string, unknown>): object | undefined {
  const found = findFixture(load(), endpoint, body);
  if (found) return found;
  const { context: _context, ...request } = body;
  const notice = message(text(`Not captured: ${endpoint} ${JSON.stringify(request).slice(0, 160)}`));
  switch (endpoint) {
    case 'guide': return { items: [] };
    case 'music/get_search_suggestions': return {};
    case 'search': return { contents: { tabbedSearchResultsRenderer: { tabs: [tab(sectionList([notice]))] } } };
    case 'browse': return {
      ...(body.continuation
        ? { continuationContents: { sectionListContinuation: { contents: [notice] } } }
        : /^MP(LY|TR)t/.test(String(body.browseId)) ? { contents: sectionList([notice]) }
        : { contents: { singleColumnBrowseResultsRenderer: { tabs: [tab(sectionList([notice]))] } } }),
    } satisfies BrowseResponse;
    // Queues and anything that writes: the client shows the error
    default: return undefined;
  }
}
