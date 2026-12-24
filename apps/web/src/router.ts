import type { ApiMap, Endpoint } from '@sdui/innertube-types';

export type PageRequest =
  | { endpoint: 'browse'; body: ApiMap['browse']['request'] }
  | { endpoint: 'search'; body: ApiMap['search']['request'] };

const url = (path: string, query: Record<string, string | undefined>) => {
  const search = new URLSearchParams(Object.entries(query).filter((e): e is [string, string] => !!e[1])).toString();
  return search ? `${path}?${search}` : path;
};

/** The address for an endpoint, or undefined when it isn't a page. */
export function hrefFor(endpoint: Endpoint | undefined): string | undefined {
  if (endpoint?.browseEndpoint) {
    const { browseId, params } = endpoint.browseEndpoint;
    if (browseId === 'FEmusic_home') return url('/', { params });
    if (browseId === 'FEmusic_explore') return url('/explore', { params });
    if (browseId.startsWith('VL')) return url('/playlist', { list: browseId.slice(2), params });
    return url(`/browse/${encodeURIComponent(browseId)}`, { params });
  }
  if (endpoint?.searchEndpoint) return url('/search', { q: endpoint.searchEndpoint.query, params: endpoint.searchEndpoint.params });
  return undefined;
}

/** The inverse: which request fills the page at this address. */
export function requestFor({ pathname, searchParams }: URL): PageRequest {
  const params = searchParams.get('params') ?? undefined;
  if (pathname === '/search') return { endpoint: 'search', body: { query: searchParams.get('q') ?? '', params } };
  let browseId = 'FEmusic_home';
  if (pathname === '/explore') browseId = 'FEmusic_explore';
  else if (pathname === '/playlist') browseId = `VL${searchParams.get('list') ?? ''}`;
  else if (pathname.startsWith('/browse/')) browseId = decodeURIComponent(pathname.slice('/browse/'.length));
  return { endpoint: 'browse', body: { browseId, params } };
}

class Router extends EventTarget {
  constructor() {
    super();
    addEventListener('popstate', () => this.#changed());
  }
  get href() { return location.pathname + location.search; }
  navigate(href: string) {
    if (href !== this.href) history.pushState(null, '', href);
    this.#changed();
  }
  #changed() { this.dispatchEvent(new Event('change')); }
}
export const router = new Router();
