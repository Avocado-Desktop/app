import { isSource, type ApiEndpoint, type ApiMap, type ErrorResponse, type Source } from '@sdui/innertube-types';

const KEY = 'source';
export const getSource = (): Source => {
  const saved = localStorage.getItem(KEY);
  return isSource(saved) ? saved : 'catalog';
};
export const setSource = (source: Source) => localStorage.setItem(KEY, source);

/** Sent with every call, like the real client does. */
const context = { client: { clientName: 'WEB_REMIX', clientVersion: '0.1.0-local', hl: 'en' } };

export async function post<E extends ApiEndpoint>(endpoint: E, body: ApiMap[E]['request'], signal?: AbortSignal): Promise<ApiMap[E]['response']> {
  const res = await fetch(`/youtubei/v1/${endpoint}?prettyPrint=false`, {
    method: 'POST',
    headers: { 'content-type': 'application/json', 'x-source': getSource() },
    body: JSON.stringify({ context, ...body }),
    signal,
  });
  const json: unknown = await res.json().catch(() => undefined);
  if (!res.ok || !json) {
    throw new Error((json as ErrorResponse | undefined)?.error.message ?? 'The API is not responding. Is the server running?');
  }
  return json as ApiMap[E]['response'];
}
