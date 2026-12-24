import { html, nothing, type ReactiveController, type ReactiveControllerHost } from 'lit';
import type { NextContinuation, RendererNode } from '@sdui/innertube-types';
import { post } from './api.ts';
import { router } from './router.ts';

/** A list can end in a node that only says how to ask for the rest. */
function split(nodes: RendererNode[]): { items: RendererNode[]; token?: string } {
  const last = nodes.at(-1);
  return last && 'continuationItemRenderer' in last
    ? { items: nodes.slice(0, -1), token: last.continuationItemRenderer.continuationEndpoint?.continuationCommand?.token } : { items: nodes };
}
const tokenOf = (continuations: NextContinuation[] | undefined) => continuations?.[0]?.nextContinuationData?.continuation;

type Host = ReactiveControllerHost & { renderRoot: HTMLElement | DocumentFragment };

/**
 * Keeps a list that the server sends in pages, and asks for the next one as its end scrolls near.
 * The host calls `reset` when its data changes and draws `items` followed by `end()`.
 */
export class Pager implements ReactiveController {
  items: RendererNode[] = [];
  #host: Host;
  #token: string | undefined;
  #search = false;
  #busy = false;
  #failed = false;
  /** Tells a late answer for replaced data from a current one. */
  #run = 0;
  #observer = new IntersectionObserver((entries) => {
    if (entries.some((e) => e.isIntersecting)) void this.#load();
  }, { rootMargin: '600px' });

  constructor(host: Host) {
    this.#host = host;
    host.addController(this);
  }
  hostConnected() { this.#watch(); }
  hostDisconnected() { this.#observer.disconnect(); }
  hostUpdated() { this.#watch(); }

  reset(nodes: RendererNode[] | undefined, continuations?: NextContinuation[]) {
    const { items, token } = split(nodes ?? []);
    this.items = items;
    this.#token = token ?? tokenOf(continuations);
    this.#search = router.page.startsWith('/search');
    this.#busy = this.#failed = false;
    this.#run++;
  }
  end() {
    if (!this.#token) return nothing;
    return html`<div class="more" style="min-height:1px">${this.#failed
      ? html`<button type="button" class="pill" @click=${() => { this.#failed = false; void this.#load(); }}>Couldn’t load more. Try again</button>` : nothing}</div>`;
  }
  /** Re-observing makes the observer report again, in case the end is still in view after a load. */
  #watch() {
    this.#observer.disconnect();
    const end = this.#host.renderRoot?.querySelector('.more');
    if (end && this.#token && !this.#failed && !this.#busy) this.#observer.observe(end);
  }
  async #load() {
    const continuation = this.#token;
    if (this.#busy || !continuation) return;
    const run = this.#run;
    this.#busy = true;
    try {
      const response = await (this.#search ? post('search', { continuation }) : post('browse', { continuation }));
      if (run !== this.#run) return;
      const page = Object.values(response.continuationContents ?? {})[0];
      const appended = response.onResponseReceivedActions?.find((a) => a.appendContinuationItemsAction)?.appendContinuationItemsAction?.continuationItems;
      const { items, token } = split(page?.contents ?? page?.items ?? appended ?? []);
      this.items = [...this.items, ...items];
      this.#token = items.length ? token ?? tokenOf(page?.continuations) : undefined;
    } catch {
      if (run === this.#run) this.#failed = true;
    }
    if (run !== this.#run) return;
    this.#busy = false;
    this.#host.requestUpdate();
  }
}
