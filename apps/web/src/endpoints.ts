/** Turns the endpoint objects inside responses into behaviour. */
import { html, type TemplateResult } from 'lit';
import { ifDefined } from 'lit/directives/if-defined.js';
import type { Endpoint } from '@sdui/innertube-types';
import { player } from './player-store.ts';
import { hrefFor, router } from './router.ts';
import { toast } from './toast.ts';

export function dispatch(endpoint: Endpoint | undefined): void {
  if (!endpoint) return;
  const href = hrefFor(endpoint);
  if (href) return router.navigate(href);
  if (endpoint.watchEndpoint) return void player.load(endpoint.watchEndpoint);
  if (endpoint.watchPlaylistEndpoint) return void player.load(endpoint.watchPlaylistEndpoint);
  if (endpoint.urlEndpoint) {
    if (/^https?:/.test(endpoint.urlEndpoint.url)) window.open(endpoint.urlEndpoint.url, '_blank', 'noopener');
    return;
  }
  toast(`Not implemented: ${Object.keys(endpoint).find((k) => /(Endpoint|Command)$/.test(k)) ?? 'unknown endpoint'}`);
}

/** A real anchor for pages, so it can be opened in a new tab; a button for actions. */
export function link(endpoint: Endpoint, content: unknown, className = 'link', label?: string): TemplateResult {
  const href = hrefFor(endpoint);
  const activate = (event: MouseEvent) => {
    event.stopPropagation();
    if (href && (event.ctrlKey || event.metaKey || event.shiftKey || event.button !== 0)) return;
    event.preventDefault();
    dispatch(endpoint);
  };
  return href
    ? html`<a class=${className} href=${href} aria-label=${ifDefined(label)} @click=${activate}>${content}</a>`
    : html`<button type="button" class=${className} aria-label=${ifDefined(label)} @click=${activate}>${content}</button>`;
}
