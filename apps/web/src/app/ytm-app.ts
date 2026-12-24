import { LitElement, css, html, nothing } from 'lit';
import { state } from 'lit/decorators.js';
import type { BrowseResponse, GuideResponse, RendererNode, Source } from '@sdui/innertube-types';
import { getSource, post, setSource } from '../api.ts';
import { renderList, renderNode } from '../registry.ts';
import { requestFor, router } from '../router.ts';
import { shared } from '../styles/shared.ts';
import { plain, thumbUrl } from '../text.ts';
import { toast, toasts } from '../toast.ts';
import './ytm-nav-bar.ts';
import './ytm-player-bar.ts';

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
  @state() private source: Source = getSource();
  private inflight: AbortController | undefined;
  private noticeTimer: ReturnType<typeof setTimeout> | undefined;

  static override styles = [shared, css`
    :host { display: block; min-height: 100vh; --page-top: 32px; }
    aside { position: fixed; top: var(--nav-h); bottom: var(--player-h); left: 0; width: var(--guide-w); padding: 12px; overflow-y: auto; display: grid; gap: 24px; align-content: start; z-index: 2; }
    main { position: relative; margin-left: var(--guide-w); padding: calc(var(--nav-h) + var(--page-top)) var(--gutter) calc(var(--player-h) + 64px); }
    .page { position: relative; transition: opacity 0.15s; }
    .page.stale { opacity: 0.5; }
    .backdrop { position: absolute; inset: 0 0 auto; height: 520px; overflow: hidden; pointer-events: none; mask-image: linear-gradient(#000, transparent); }
    .backdrop img { width: 100%; height: 100%; object-fit: cover; filter: blur(70px) saturate(0.8); opacity: 0.28; transform: scale(1.2); }
    .error { display: grid; gap: 16px; justify-items: start; padding-top: 48px; }
    .toast { position: fixed; z-index: 10; left: 50%; bottom: calc(var(--player-h) + 20px); translate: -50% 0; max-width: min(90vw, 520px); padding: 12px 18px; border-radius: var(--radius); background: var(--text); color: var(--bg); font-weight: 600; }
    @media (max-width: 820px) {
      :host { --page-top: 72px; }
      aside { bottom: auto; width: auto; right: 0; display: flex; gap: 4px; padding: 6px 12px; overflow-x: auto; background: var(--bg); scrollbar-width: none; }
      main { margin-left: 0; }
    }
  `];

  override connectedCallback() {
    super.connectedCallback();
    router.addEventListener('change', this.load);
    toasts.addEventListener('toast', this.onToast);
    void this.load();
    void this.loadGuide();
  }
  override disconnectedCallback() {
    super.disconnectedCallback();
    router.removeEventListener('change', this.load);
    toasts.removeEventListener('toast', this.onToast);
    this.inflight?.abort();
  }

  private load = async () => {
    this.inflight?.abort();
    const { signal } = (this.inflight = new AbortController());
    this.loading = true;
    try {
      const request = requestFor(new URL(location.href));
      const page = request.endpoint === 'search'
        ? await post('search', request.body, signal) : await post('browse', request.body, signal);
      if (signal.aborted) return;
      this.page = page;
      this.error = '';
      document.title = [request.endpoint === 'search' ? request.body.query : titleOf(page), 'Relay'].filter(Boolean).join(' · ');
      scrollTo(0, 0);
    } catch (error) {
      if (signal.aborted) return;
      this.error = error instanceof Error ? error.message : 'Something went wrong.';
      document.title = 'Relay';
    }
    this.loading = false;
  };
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
  private onSource = (event: CustomEvent<Source>) => {
    setSource(event.detail);
    this.source = event.detail;
    void this.loadGuide();
    // Ids from one source mean nothing in the other
    router.navigate('/');
  };

  override render() {
    const backdrop = thumbUrl(this.page?.background?.musicThumbnailRenderer.thumbnail.thumbnails, 400);
    return html`
      <ytm-nav-bar .source=${this.source} .loading=${this.loading} @source-change=${this.onSource}></ytm-nav-bar>
      <aside><nav aria-label="Main" style="display:contents">${renderList(this.guide?.items)}</nav></aside>
      <main aria-busy=${this.loading ? 'true' : 'false'}>
        ${backdrop && !this.error ? html`<div class="backdrop"><img src=${backdrop} alt=""></div>` : nothing}
        ${this.error
          ? html`<div class="error"><h1>That page didn’t load</h1><p class="muted">${this.error}</p>
              <button type="button" class="pill" @click=${this.load}>Try again</button></div>`
          : html`<div class="page ${this.loading && this.page ? 'stale' : ''}">${renderNode(this.page?.header)}${renderNode(this.page?.contents)}</div>`}
      </main>
      <ytm-player-bar></ytm-player-bar>
      <div role="status">${this.notice ? html`<div class="toast">${this.notice}</div>` : nothing}</div>`;
  }
}
customElements.define('ytm-app', App);
