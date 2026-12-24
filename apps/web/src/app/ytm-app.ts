import { LitElement, css, html, nothing } from 'lit';
import { state } from 'lit/decorators.js';
import type { BrowseResponse, GuideResponse, RendererNode } from '@sdui/innertube-types';
import { post } from '../api.ts';
import { library } from '../library-store.ts';
import { player } from '../player-store.ts';
import { renderNode } from '../registry.ts';
import { requestFor, router } from '../router.ts';
import { onKeydown } from '../shortcuts.ts';
import { StoreController } from '../store-controller.ts';
import { shared } from '../styles/shared.ts';
import { plain, thumbUrl } from '../text.ts';
import { toast, toasts } from '../toast.ts';
import './ytm-nav-bar.ts';
import './ytm-player-bar.ts';
import './ytm-player-page.ts';
import './ytm-popups.ts';

function titleOf(page: BrowseResponse): string | undefined {
  const header = page.header && 'musicImmersiveHeaderRenderer' in page.header ? page.header.musicImmersiveHeaderRenderer : undefined;
  if (header) return plain(header.title);
  if (!page.contents || !('twoColumnBrowseResultsRenderer' in page.contents)) return undefined;
  const content = page.contents.twoColumnBrowseResultsRenderer.tabs[0]?.tabRenderer.content;
  const first: RendererNode | undefined = content && 'sectionListRenderer' in content ? content.sectionListRenderer.contents?.[0] : undefined;
  return first && 'musicResponsiveHeaderRenderer' in first ? plain(first.musicResponsiveHeaderRenderer.title) : undefined;
}

class App extends LitElement {
  @state() private page: BrowseResponse | undefined;
  @state() private guide: GuideResponse | undefined;
  @state() private error = '';
  @state() private loading = true;
  @state() private notice = '';
  /** The listener's choice on wide screens; medium ones always get the mini guide. */
  @state() private collapsed = localStorage.getItem('guide') === 'mini';
  private medium = matchMedia('(max-width: 1149px)');
  private inflight: AbortController | undefined;
  private noticeTimer: ReturnType<typeof setTimeout> | undefined;
  /** The address `page` was fetched for. */
  private shown: string | undefined;
  private pageTitle: string | undefined;

  constructor() {
    super();
    new StoreController(this, player);
  }
  static override styles = [shared, css`
    :host { display: block; min-height: 100vh; --page-top: calc(var(--nav-h) + 46px); }
    :host([search]) { --page-top: calc(var(--nav-h) + 6px); --gutter: max(16px, calc((100vw - var(--guide-w) - 860px) / 2)); --shelf-title: 24px; }
    /* The logo is wider than the mini guide, so page artwork runs beneath both instead of ending behind it */
    :host([mini]) { --guide-w: 72px; --bleed: 72px; --guide-dir: column; --guide-justify: center; --guide-gap: 6px; --guide-h: 64px; --guide-pad: 2px; --guide-font: 10px; --guide-secondary: none; }
    aside { position: fixed; z-index: 3; inset: 0 auto 0 0; width: var(--guide-w); padding: calc(var(--nav-h) + 8px) 7px var(--player-h) 8px; background: var(--bg); border-right: 1px solid var(--line); }
    :host([mini]) aside { padding-inline: 4px; }
    :host([mini]:not([watching])) aside { background: none; border-color: transparent; }
    aside nav { display: flex; flex-direction: column; height: 100%; }
    hr { flex: none; height: 1px; margin: 24px 16px; border: 0; background: var(--line); }
    :host([mini]) hr { display: none; }
    main { position: relative; margin-left: var(--guide-w); padding: var(--page-top) var(--gutter) calc(var(--player-h) + var(--pivot-h) + 48px); }
    .page { position: relative; transition: opacity 0.15s; }
    .page.stale { opacity: 0.5; }
    .backdrop { position: absolute; inset: 0 0 auto calc(-1 * var(--bleed, 0px)); height: 640px; overflow: hidden; pointer-events: none; mask-image: linear-gradient(#000, transparent); }
    .backdrop img { width: 100%; height: 100%; object-fit: cover; filter: blur(80px); opacity: 0.35; transform: scale(1.3); }
    .error { display: grid; gap: 16px; justify-items: start; padding-top: 48px; }
    .toast { position: fixed; z-index: 30; left: 24px; bottom: calc(var(--player-h) + var(--pivot-h) + 24px); max-width: min(90vw, 480px); padding: 16px 24px; border-radius: 4px; background: #fff; color: #030303; font-size: 14px; animation: pop 0.2s var(--ease); }
    @keyframes pop { from { transform: translateY(100%); opacity: 0; } }
    @media (max-width: 615px) {
      :host, :host([mini]) { --guide-w: 0px; --bleed: 0px; --guide-section: contents; --guide-current: none; --guide-h: 56px; --page-top: calc(var(--nav-h) + 12px); }
      aside, :host([mini]) aside, :host([mini]:not([watching])) aside { inset: auto 0 0; z-index: 4; width: auto; height: var(--pivot-h); padding: 0; display: flex; overflow: hidden; background: var(--bar); border: 0; }
      aside nav { display: contents; }
      .toast { left: 16px; }
    }
  `];

  override connectedCallback() {
    super.connectedCallback();
    router.addEventListener('change', this.onRoute);
    library.addEventListener('edit', this.onEdit);
    toasts.addEventListener('toast', this.onToast);
    this.medium.addEventListener('change', this.onResize);
    addEventListener('keydown', onKeydown);
    void this.loadGuide();
    this.onRoute();
  }
  override disconnectedCallback() {
    super.disconnectedCallback();
    router.removeEventListener('change', this.onRoute);
    library.removeEventListener('edit', this.onEdit);
    toasts.removeEventListener('toast', this.onToast);
    this.medium.removeEventListener('change', this.onResize);
    removeEventListener('keydown', onKeydown);
    this.inflight?.abort();
  }
  override willUpdate() {
    this.toggleAttribute('mini', this.collapsed || this.medium.matches);
    this.toggleAttribute('watching', router.watching);
    this.toggleAttribute('search', router.page.startsWith('/search'));
    const root = document.documentElement;
    // Locking the page hides its scrollbar; the bars keep that space free so their buttons don't shift
    if (router.watching && !root.classList.contains('locked')) root.style.setProperty('--scrollbar', `${innerWidth - root.clientWidth}px`);
    if (!router.watching) root.style.removeProperty('--scrollbar');
    root.classList.toggle('locked', router.watching);
    const { current, playing } = player;
    document.title = (playing || router.watching) && current
      ? `${plain(current.title)} - ${plain(current.shortBylineText)} | Avocado` : this.pageTitle ? `${this.pageTitle} | Avocado` : 'Avocado';
  }

  private onResize = () => this.requestUpdate();
  private onRoute = () => {
    this.requestUpdate();
    if (router.watching) {
      // Arrived by address or history: line the player up with it, but leave starting to the listener
      const { videoId, playlistId } = router.watchParams;
      const queued = playlistId === player.playlistId ? player.queue.find((i) => i.videoId === videoId) : undefined;
      if (!player.loading && player.current?.videoId !== videoId) {
        if (queued) player.jump(queued);
        else if (videoId || playlistId) void player.load({ videoId, playlistId }, { play: false });
      }
    }
    // The page under the player is still there when the sheet closes
    if (router.page !== this.shown) void this.load();
  };
  /** Something in the library changed: refetch in place, without the loading state or a scroll jump. */
  private onEdit = () => {
    void this.loadGuide();
    // Home is long and rating-independent; refetching would throw away its loaded shelves
    if (!/^\/(\?|$)/.test(router.page)) void this.load(true);
  };
  private async load(quiet = false) {
    const href = router.page;
    this.inflight?.abort();
    const { signal } = (this.inflight = new AbortController());
    this.loading = !quiet;
    try {
      const request = requestFor(new URL(href, location.href));
      const page = request.endpoint === 'search'
        ? await post('search', request.body, signal) : await post('browse', request.body, signal);
      if (signal.aborted) return;
      this.page = page;
      this.error = '';
      this.pageTitle = request.endpoint === 'search' ? request.body.query : titleOf(page);
      this.shown = href;
      if (!quiet) scrollTo(0, 0);
    } catch (error) {
      if (signal.aborted) return;
      this.error = error instanceof Error ? error.message : 'Something went wrong.';
      this.pageTitle = undefined;
      this.shown = undefined;
    }
    this.loading = false;
  }
  private async loadGuide() {
    try {
      this.guide = await post('guide', {});
    } catch {
      toast('The sidebar could not be loaded.');
    }
  }
  private onToast = (event: Event) => {
    this.notice = (event as CustomEvent<string>).detail;
    clearTimeout(this.noticeTimer);
    this.noticeTimer = setTimeout(() => { this.notice = ''; }, 4000);
  };
  private toggleGuide() {
    this.collapsed = !this.collapsed;
    localStorage.setItem('guide', this.collapsed ? 'mini' : 'full');
  }

  override render() {
    const backdrop = thumbUrl(this.page?.background?.musicThumbnailRenderer.thumbnail.thumbnails, 400);
    const mini = this.collapsed || this.medium.matches;
    return html`
      <ytm-nav-bar ?mini=${mini} ?search=${router.page.startsWith('/search')} .loading=${this.loading || player.loading} @toggle-guide=${this.toggleGuide}></ytm-nav-bar>
      <aside><nav aria-label="Main">${this.guide?.items.map((section, i) => html`${i ? html`<hr>` : nothing}${renderNode(section)}`)}</nav></aside>
      <main aria-busy=${this.loading ? 'true' : 'false'} ?inert=${router.watching}>
        ${backdrop && !this.error ? html`<div class="backdrop"><img src=${backdrop} alt=""></div>` : nothing}
        ${this.error
          ? html`<div class="error"><h1>That page didn’t load</h1><p class="muted">${this.error}</p>
              <button type="button" class="pill" @click=${() => this.load()}>Try again</button></div>`
          : html`<div class="page ${this.loading && this.page ? 'stale' : ''}">${renderNode(this.page?.header)}${renderNode(this.page?.contents)}</div>`}
      </main>
      <ytm-player-page ?open=${router.watching}></ytm-player-page>
      <ytm-player-bar></ytm-player-bar>
      <ytm-popup-menu></ytm-popup-menu>
      <ytm-dialogs></ytm-dialogs>
      <div role="status">${this.notice ? html`<div class="toast">${this.notice}</div>` : nothing}</div>`;
  }
}
customElements.define('ytm-app', App);
