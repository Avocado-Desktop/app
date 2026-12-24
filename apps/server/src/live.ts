import type { ApiEndpoint } from '@sdui/innertube-types';

/**
 * Forwards requests to the real YouTube Music API as its web client, signed out: no cookies, no account.
 * What identifies the client comes from the site itself, so it follows YouTube's releases.
 */
const ORIGIN = 'https://music.youtube.com';
const CLIENT = { name: 'WEB_REMIX', id: 67 };
const MAX_AGE_MS = 6 * 60 * 60 * 1000;
const TIMEOUT_MS = 15_000;

/** Everything that only reads. The rest needs an account. */
const READS = new Set<ApiEndpoint>(['guide', 'browse', 'search', 'next', 'music/get_search_suggestions', 'music/get_queue', 'share/get_share_panel']);

export interface Session { version: string; visitorData: string }
export interface LiveResult { status: number; json: object }

const failure = (code: number, message: string, status: string): LiveResult => ({ status: code, json: { error: { code, message, status } } });

/** `sw.js_data` is what the site's service worker boots from: positional arrays behind an anti-JSON prefix. */
export function parseSession(source: string): Session {
  const data = JSON.parse(source.replace(/^\)\]\}'\s*/, ''));
  const device: unknown = data?.[0]?.[2]?.[0]?.[0];
  const [visitorData, , id, version] = Array.isArray(device) ? device.slice(13, 17) : [];
  if (String(id) !== String(CLIENT.id) || typeof version !== 'string' || !/^\d+(\.\d+)+$/.test(version) || typeof visitorData !== 'string') {
    throw new Error('sw.js_data has changed shape');
  }
  return { version, visitorData };
}

let session: { value: Promise<Session>; at: number } | undefined;
function getSession(userAgent: string): Promise<Session> {
  if (session && Date.now() - session.at < MAX_AGE_MS) return session.value;
  const value = fetch(`${ORIGIN}/sw.js_data`, { headers: { 'user-agent': userAgent }, signal: AbortSignal.timeout(TIMEOUT_MS) })
    .then(async (res) => {
      if (!res.ok) throw new Error(`sw.js_data answered ${res.status}`);
      const found = parseSession(await res.text());
      console.log(`Live: ${CLIENT.name} (${CLIENT.id}) ${found.version}`);
      return found;
    });
  const entry = { value, at: Date.now() };
  session = entry;
  value.catch(() => { if (session === entry) session = undefined; });
  return value;
}

export async function fromLive(endpoint: ApiEndpoint, body: Record<string, unknown>, userAgent: string): Promise<LiveResult> {
  if (!READS.has(endpoint)) return failure(401, 'Live is signed out, so it can’t change anything. Switch to Catalog to like, save or subscribe.', 'UNAUTHENTICATED');
  try {
    const { version, visitorData } = await getSession(userAgent);
    const { context: _ours, ...request } = body;
    const res = await fetch(`${ORIGIN}/youtubei/v1/${endpoint}?prettyPrint=false`, {
      method: 'POST',
      headers: {
        'content-type': 'application/json', 'user-agent': userAgent, origin: ORIGIN, referer: `${ORIGIN}/`,
        'x-youtube-client-name': String(CLIENT.id), 'x-youtube-client-version': version, 'x-goog-visitor-id': visitorData,
      },
      body: JSON.stringify({
        context: { client: { clientName: CLIENT.name, clientVersion: version, visitorData, hl: 'en', platform: 'DESKTOP' }, user: { lockedSafetyMode: false }, request: { useSsl: true } },
        ...request,
      }),
      signal: AbortSignal.timeout(TIMEOUT_MS),
    });
    const json: unknown = await res.json().catch(() => undefined);
    if (!json || typeof json !== 'object') return failure(502, `YouTube Music answered ${res.status} without JSON.`, 'UNAVAILABLE');
    // A rejected session may be the cause, so the next request starts a new one
    if (res.status === 400 || res.status === 403) session = undefined;
    return { status: res.status, json };
  } catch (error) {
    console.error(`Live ${endpoint} failed:`, error);
    return failure(502, 'YouTube Music could not be reached.', 'UNAVAILABLE');
  }
}
