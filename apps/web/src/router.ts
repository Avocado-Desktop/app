import type { ApiMap, Endpoint } from '@sdui/innertube-types';

export type PageRequest =
  | { endpoint: 'browse'; body: ApiMap['browse']['request'] }
  | { endpoint: 'search'; body: ApiMap['search']['request'] };

const url = (path: string, query: Record<string, string | undefined>) => {
  const search = new URLSearchParams(Object.entries(query).filter((e): e is [string, string] => !!e[1])).toString();
  return search ? `${path}?${search}` : path;
};
const PATHS: Record<string, string> = { FEmusic_home: '/', FEmusic_explore: '/explore', FEmusic_library_landing: '/library' };

/** The address for an endpoint, or undefined when it isn't a page. */
export function hrefFor(endpoint: Endpoint | undefined): string | undefined {
  if (endpoint?.browseEndpoint) {
    const { browseId, params } = endpoint.browseEndpoint;
    if (PATHS[browseId]) return url(PATHS[browseId], { params });
    if (browseId.startsWith('VL')) return url('/playlist', { list: browseId.slice(2), params });
    return url(`/browse/${encodeURIComponent(browseId)}`, { params });
  }
  if (endpoint?.searchEndpoint) return url('/search', { q: endpoint.searchEndpoint.query, params: endpoint.searchEndpoint.params });
  return undefined;
}
export const watchHref = (videoId: string, playlistId?: string) => url('/watch', { v: videoId, list: playlistId });

/** The inverse: which request fills the page at this address. */
export function requestFor({ pathname, searchParams }: URL): PageRequest {
  const params = searchParams.get('params') ?? undefined;
  if (pathname === '/search') return { endpoint: 'search', body: { query: searchParams.get('q') ?? '', params } };
  let browseId = Object.keys(PATHS).find((id) => PATHS[id] === pathname) ?? 'FEmusic_home';
  if (pathname === '/playlist') browseId = `VL${searchParams.get('list') ?? ''}`;
  else if (pathname.startsWith('/browse/')) browseId = decodeURIComponent(pathname.slice('/browse/'.length));
  return { endpoint: 'browse', body: { browseId, params } };
}

/** `/watch` is a sheet over a page, so the router remembers which page lies beneath it. */
class Router extends EventTarget {
  page = location.pathname === '/watch' ? '/' : location.pathname + location.search;

  constructor() {
    super();
    addEventListener('popstate', () => this.#changed());
  }
  get href() { return location.pathname + location.search; }
  get watching() { return location.pathname === '/watch'; }
  /** `v` and `list` of the current `/watch` address. */
  get watchParams() {
    const query = new URLSearchParams(location.search);
    return { videoId: query.get('v') ?? undefined, playlistId: query.get('list') ?? undefined };
  }
  navigate(href: string, { replace = false } = {}) {
    // `over` marks a sheet opened from inside the app, so closing it can simply go back
    const over = replace ? (history.state as { over?: boolean } | null)?.over : href.startsWith('/watch') && !this.watching;
    if (href !== this.href) history[replace ? 'replaceState' : 'pushState']({ over: !!over }, '', href);
    this.#changed();
  }
  closeWatch() {
    if (!this.watching) return;
    if ((history.state as { over?: boolean } | null)?.over) history.back();
    else this.navigate(this.page);
  }
  #changed() {
    if (!this.watching) this.page = this.href;
    this.dispatchEvent(new Event('change'));
  }
}
export const router = new Router();
