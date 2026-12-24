import { LitElement, css, html, nothing, type PropertyValues } from 'lit';
import { property, state } from 'lit/decorators.js';
import type { BrowseResponse, RendererMap } from '@sdui/innertube-types';
import { post } from '../api.ts';
import { icon } from '../icons.ts';
import { player } from '../player-store.ts';
import { popups } from '../popups.ts';
import { renderNode } from '../registry.ts';
import { router } from '../router.ts';
import { StoreController } from '../store-controller.ts';
import { shared } from '../styles/shared.ts';
import { plain, renderText, thumbUrl } from '../text.ts';
import './ytm-controls.ts';
import './ytm-queue.ts';

const UP_NEXT = 'Up next';
type Tab = RendererMap['tabRenderer'];

/** The sheet that slides over the page: artwork beside the queue, lyrics and related songs. */
class PlayerPage extends LitElement {
  @property({ type: Boolean, reflect: true }) open = false;
  @state() private selected = UP_NEXT;
  @state() private pages = new Map<string, BrowseResponse | 'loading' | 'failed'>();
  /** Narrow screens show the tabs as a second sheet over the controls. */
  @state() private drawer = false;
  private lastVideo: string | undefined;

  constructor() {
    super();
    new StoreController(this, player);
  }
  static override styles = [shared, css`
    :host {
      position: fixed; z-index: 2; inset: var(--nav-h) 0 var(--player-h) var(--guide-w); background: var(--bg);
      transform: translateY(100%); visibility: hidden; transition: transform 0.3s var(--ease), visibility 0s 0.3s;
    }
    :host([open]) { transform: none; visibility: visible; transition: transform 0.3s var(--ease); }
    /* YouTube Music's own steps for the space around and between the two columns */
    .layout { --pad-y: 64px; --pad-x: 96px; --side: 36%; height: 100%; display: grid; grid-template-columns: minmax(0, 1fr) min(800px, var(--side)); gap: var(--pad-x); padding: var(--pad-y) var(--pad-x) 0; }
    @media (max-width: 1799px) { .layout { --pad-y: 48px; --pad-x: 64px; } }
    @media (max-width: 1577px) { .layout { --pad-y: 40px; --pad-x: 56px; } }
    @media (max-width: 1363px) { .layout { --pad-y: 32px; } }
    @media (max-width: 1149px) { .layout { --pad-y: 24px; --pad-x: 48px; --side: 40%; } }
    .main { position: relative; min-height: 0; padding-bottom: var(--pad-y); display: grid; place-items: center; container-type: size; }
    .art { position: relative; width: min(100cqw, 100cqh, 800px); aspect-ratio: 1; border-radius: 8px; overflow: hidden; }
    .art > img { display: block; width: 100%; height: 100%; object-fit: contain; }
    .veil { position: absolute; inset: 0; display: grid; place-items: center; width: 100%; background: linear-gradient(rgb(0 0 0 / 0.55), transparent 30%); opacity: 0; transition: opacity 0.2s; }
    .veil span { display: grid; place-items: center; width: 68px; height: 48px; border-radius: 12px; background: rgb(0 0 0 / 0.6); }
    .art:hover .veil, .art:focus-within .veil { opacity: 1; }
    .close { position: absolute; top: 8px; right: 8px; opacity: 0; }
    .art:hover .close, .close:focus-visible { opacity: 1; }
    .side { min-height: 0; display: flex; flex-direction: column; }
    .tabs { display: flex; flex: none; border-bottom: 1px solid var(--line); }
    .tabs button { flex: 1; height: 48px; padding: 0 12px; text-align: center; font-size: 14px; font-weight: 500; text-transform: uppercase; color: var(--muted); border-bottom: 2px solid transparent; }
    .tabs button:hover:not(:disabled) { color: var(--text); }
    .tabs button[aria-selected='true'] { color: var(--text); border-color: var(--text); }
    .tabs button:disabled { opacity: 0.4; cursor: default; }
    .panel { flex: 1; min-height: 0; overflow-y: auto; overscroll-behavior: contain; scrollbar-width: thin; padding: 16px 0 24px; --shelf-gap: 40px; --shelf-title: 24px; }
    .center { display: grid; place-items: center; gap: 16px; padding: 48px 0; text-align: center; }
    .phone { display: none; }
    /* One column that scrolls as a whole */
    @media (max-width: 935px) and (min-width: 616px) {
      .layout { display: flex; flex-direction: column; gap: 64px; padding: 16px 32px 0; overflow-y: auto; }
      .main { flex: none; height: 56.25vw; padding: 0; }
      .side { flex: 1 0 auto; min-height: 300px; }
      .panel { flex: none; overflow: visible; padding-inline: 16px; }
    }

    @media (max-width: 615px) {
      :host { inset: 0; z-index: 6; }
      .layout { display: flex; flex-direction: column; gap: 0; padding: 0; }
      .phone { display: block; }
      .top { display: flex; justify-content: space-between; padding: 12px 8px 0 24px; flex: none; }
      .main { flex: 1; padding: 16px 32px; }
      .art { width: min(100cqw - 64px, 100cqh - 32px); }
      .side { flex: none; }
      .tabs { border: 0; }
      .tabs button { text-transform: none; height: 72px; border: 0; }
      .panel { display: none; }
      :host([drawer]) .side { position: absolute; inset: 0; background: #1d1d1d; }
      :host([drawer]) .panel { display: block; padding: 16px 16px 24px; }
      :host([drawer]) .tabs { border-bottom: 1px solid var(--line); }
      :host([drawer]) .tabs button { height: 48px; }
      :host([drawer]) .tabs button[aria-selected='true'] { border-bottom: 2px solid var(--text); }
      .drawer-head { display: none; }
      :host([drawer]) .drawer-head { display: flex; align-items: center; gap: 12px; padding: 12px 8px 12px 16px; }
      .drawer-head img { width: 48px; height: 48px; object-fit: cover; border-radius: 4px; }
      .drawer-head .text { flex: 1; min-width: 0; }
    }
  `];

  override willUpdate(changed: PropertyValues<this>) {
    const videoId = player.current?.videoId;
    if (videoId !== this.lastVideo) {
      this.lastVideo = videoId;
      this.pages = new Map();
    }
    if (changed.has('open') && !this.open) this.drawer = false;
    this.toggleAttribute('drawer', this.drawer);
  }
  override updated() {
    if (!this.open || !player.current) return;
    void player.refreshTabs();
    const tab = this.currentTab;
    if (tab && this.idOf(tab) && !this.pages.has(tab.title!)) void this.loadTab(tab);
  }
  private get currentTab(): Tab | undefined { return player.tabs.find((t) => t.title === this.selected); }
  private idOf = (tab: Tab) => tab.endpoint?.browseEndpoint?.browseId;

  private async loadTab(tab: Tab) {
    const { pages } = this;
    const browseId = this.idOf(tab);
    const store = (value: BrowseResponse | 'loading' | 'failed') => {
      pages.set(tab.title!, value);
      if (pages === this.pages) this.requestUpdate(); // otherwise another song is on by now
    };
    store('loading');
    try {
      store(await post('browse', { browseId, params: tab.endpoint?.browseEndpoint?.params }));
    } catch {
      store('failed');
    }
  }
  private select(title: string) {
    this.drawer = !(this.drawer && this.selected === title);
    this.selected = title;
  }
  private onTabKey(event: KeyboardEvent) {
    const step = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
    if (!step) return;
    event.preventDefault();
    const tabs = [...this.renderRoot.querySelectorAll<HTMLButtonElement>('[role=tab]:not(:disabled)')];
    const next = tabs[(tabs.indexOf(event.currentTarget as HTMLButtonElement) + step + tabs.length) % tabs.length];
    next?.focus();
    if (next) this.selected = next.dataset.title!;
  }

  private renderPanel() {
    if (this.selected === UP_NEXT) return html`<ytm-queue .active=${this.open}></ytm-queue>`;
    const tab = this.currentTab;
    // Comments arrive as an empty list that only says how to ask for more
    const empty = tab?.content && 'sectionListRenderer' in tab.content && !tab.content.sectionListRenderer.contents?.length;
    if (tab?.content && !empty) return renderNode(tab.content);
    const page = this.pages.get(this.selected);
    if (tab && page === 'failed') {
      return html`<div class="center"><p class="muted">${this.selected} couldn’t be loaded.</p><button type="button" class="pill" @click=${() => this.loadTab(tab)}>Try again</button></div>`;
    }
    if (page && page !== 'loading' && page !== 'failed') return renderNode(page.contents);
    if (tab && !empty && this.idOf(tab)) return html`<div class="center"><div class="spinner"></div></div>`;
    return html`<div class="center"><p class="muted">${this.selected} not available</p></div>`;
  }
  override render() {
    const { current, playing } = player;
    if (!current) return html`<div class="center">${player.loading ? html`<div class="spinner"></div>` : html`<p class="muted">Nothing is playing.</p>`}</div>`;
    // Before the first tabs arrive, or when a recording has none, keep the usual two in place
    const tabs = player.tabs.length ? player.tabs : [{ title: 'Lyrics', unselectable: true }, { title: 'Related', unselectable: true }];
    const art = thumbUrl(current.thumbnail.thumbnails, 1000);
    const tabButton = (title: string, disabled = false) => html`<button type="button" role="tab" data-title=${title} ?disabled=${disabled}
      aria-selected=${this.selected === title ? 'true' : 'false'} tabindex=${this.selected === title ? 0 : -1}
      @keydown=${this.onTabKey} @click=${() => this.select(title)}>${title}</button>`;
    return html`<div class="layout">
      <div class="top phone">
        <button type="button" class="icon-button" aria-label="Close player page" @click=${() => router.closeWatch()}>${icon('EXPAND')}</button>
        ${renderNode(current.menu)}
      </div>
      <div class="main"><div class="art" @contextmenu=${(e: MouseEvent) => popups.contextMenu(e, current.menu)}>
        <img src=${art ?? ''} alt="">
        <button type="button" class="veil" aria-label=${playing ? 'Pause' : 'Play'} @click=${() => player.toggle()}><span>${icon(playing ? 'PAUSE' : 'PLAY_ARROW', 28)}</span></button>
        <button type="button" class="icon-button close" aria-label="Close player page" title="Close player page (Q)" @click=${() => router.closeWatch()}>${icon('EXPAND')}</button>
      </div></div>
      <ytm-phone-controls class="phone"></ytm-phone-controls>
      <div class="side">
        <div class="drawer-head phone">
          <img src=${thumbUrl(current.thumbnail.thumbnails, 100) ?? ''} alt="">
          <div class="text"><div class="clip">${plain(current.title)}</div><div class="clip muted">${renderText(current.shortBylineText)}</div></div>
          <button type="button" class="icon-button" aria-label=${playing ? 'Pause' : 'Play'} @click=${() => player.toggle()}>${icon(playing ? 'PAUSE' : 'PLAY_ARROW')}</button>
          <button type="button" class="icon-button" aria-label="Close" @click=${() => { this.drawer = false; }}>${icon('EXPAND')}</button>
        </div>
        <div class="tabs" role="tablist">
          ${tabButton(UP_NEXT)}
          ${tabs.map((t) => tabButton(t.title ?? '', !!t.unselectable))}
        </div>
        <div class="panel" role="tabpanel" aria-label=${this.selected}>${this.renderPanel()}</div>
      </div>
    </div>`;
  }
}
customElements.define('ytm-player-page', PlayerPage);
