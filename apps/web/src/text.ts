import { html, nothing } from 'lit';
import type { Text } from '@sdui/innertube-types';
import { link } from './endpoints.ts';

export const plain = (text: Text | undefined): string => text?.simpleText ?? text?.runs?.map((r) => r.text).join('') ?? '';

/** Draws formatted text: each run is a span, a bold span, or a link when it carries an endpoint. */
export function renderText(text: Text | undefined) {
  if (!text) return nothing;
  if (!text.runs) return text.simpleText ?? nothing;
  return text.runs.map((r) =>
    r.navigationEndpoint ? link(r.navigationEndpoint, r.text) : r.bold ? html`<b>${r.text}</b>` : r.text);
}
export const thumbUrl = (list: { url: string; width?: number }[] | undefined, width: number) =>
  (list?.find((t) => (t.width ?? 0) >= width) ?? list?.at(-1))?.url;
