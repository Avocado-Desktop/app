import { LitElement, css, html, nothing } from 'lit';
import { property, query, state } from 'lit/decorators.js';
import type { Source, SuggestionsResponse } from '@sdui/innertube-types';
import { getSource, post, setSource } from '../api.ts';
import { icon } from '../icons.ts';
import { popups } from '../popups.ts';
import { renderList } from '../registry.ts';
import { hrefFor, router } from '../router.ts';
import { shared } from '../styles/shared.ts';

const DEBOUNCE_MS = 150;

class NavBar extends LitElement {
  @property({ attribute: false }) loading = false;
  @state() private value = '';
  @state() private open = false;
  @state() private scrolled = false;
  @state() private settings = false;
  /** On small screens the box is an icon until asked for. */
  @state() private searching = false;
  @state() private suggestions: SuggestionsResponse['contents'];
  @query('input[type=search]') private input!: HTMLInputElement;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private inflight: AbortController | undefined;

  static override styles = [shared, css`
    header { position: fixed; z-index: 4; inset: 0 0 auto; height: var(--nav-h); display: flex; align-items: center; padding-right: var(--scrollbar, 0px); border-bottom: 1px solid transparent; transition: background 0.2s; }
    header.solid { background: var(--bg); border-color: var(--line); }
    .left { display: flex; align-items: center; gap: 12px; flex: none; width: max(var(--guide-w), 148px); padding-left: 16px; }
    :host([mini]) .left { width: 172px; }
    .logo { display: flex; align-items: center; gap: 6px; font: 800 18px var(--display); letter-spacing: -0.03em; }
    .logo img { width: 24px; }
    form { position: relative; flex: 0 1 480px; min-width: 0; margin-left: var(--gutter); }
    :host([mini]) form { margin-left: 0; }
    :host([search]) form { position: absolute; left: max(calc(var(--guide-w) + var(--gutter)), 160px); width: min(480px, 100vw - 280px); margin: 0; }
    .search-button, .back { display: none; }
    .field { display: flex; align-items: center; gap: 14px; height: 42px; padding: 0 16px; border-radius: 8px; background: rgb(255 255 255 / 0.15); border: 1px solid var(--fill-strong); }
    .field:focus-within { background: var(--bar); }
    form.open .field { border-radius: 8px 8px 0 0; }
    .field > svg, .back { color: rgb(255 255 255 / 0.5); }
    input { flex: 1; min-width: 0; background: none; border: 0; outline: 0; appearance: none; }
    input::-webkit-search-cancel-button { display: none; }
    input::placeholder { color: rgb(255 255 255 / 0.5); opacity: 1; }
    .results { position: absolute; top: 100%; inset-inline: 0; max-height: calc(100vh - 160px); overflow-y: auto; padding: 8px 0; background: var(--bar); border: 1px solid var(--fill-strong); border-top: 0; border-radius: 0 0 8px 8px; }
    .results section + section { border-top: 1px solid var(--line); margin-top: 8px; padding-top: 8px; }
    .results ytm-list-item { margin: 0 8px; }
    .right { margin-left: auto; padding-right: var(--gutter); display: flex; align-items: center; position: relative; }
    .settings { position: absolute; top: 44px; right: var(--gutter); width: 300px; padding: 16px 0; background: var(--menu); border: 1px solid var(--line); border-radius: 2px; font-size: 14px; }
    .settings h3 { padding: 0 16px 8px; font: 500 12px 'Roboto Variable', sans-serif; color: var(--muted); }
    .settings button { display: flex; align-items: center; gap: 16px; width: 100%; min-height: 48px; padding: 8px 16px; }
    .settings button:hover, .settings button:focus-visible { background: var(--fill); outline: 0; border-radius: 0; }
    .settings span { flex: 1; }
    .settings small { display: block; margin-top: 4px; font-size: 12px; color: var(--muted); }
    .progress { position: absolute; inset: auto 0 -1px; height: 2px; overflow: hidden; }
    .progress::after { content: ''; position: absolute; inset: 0; width: 30%; background: var(--accent); animation: slide 1s infinite linear; }
    @keyframes slide { from { left: -30%; } to { left: 100%; } }
    @media (max-width: 1149px) {
      :host([mini]) .left { width: 148px; }
      :host([mini]:not([search])) form { margin-inline: auto; }
      .right { margin-left: 0; }
      :host([search]) .right { margin-left: auto; }
    }
    @media (max-width: 935px) {
      .right { margin-left: auto; gap: 6px; }
      .search-button { display: inline-grid; }
      form, :host([mini]:not([search])) form, :host([search]) form { display: none; position: absolute; z-index: 1; left: 16px; width: min(480px, 100vw - 32px); margin: 0; }
      form.searching, :host([mini]:not([search])) form.searching, :host([search]) form.searching { display: block; }
      .field { background: var(--bar); }
      /* Icons set their own display inline */
      .field > svg { display: none !important; }
      .back { display: block; color: var(--text); }
    }
    @media (max-width: 615px) { .left, :host([mini]) .left { width: auto; } .menu-button { display: none; } .right { padding-right: 4px; } .settings { right: 8px; } }
  `];

  override connectedCallback() {
    super.connectedCallback();
    router.addEventListener('change', this.onRoute);
    document.addEventListener('pointerdown', this.onOutside);
    addEventListener('scroll', this.onScroll, { passive: true });
    addEventListener('focus-search', this.onFocusSearch);
    this.onRoute();
  }
  override disconnectedCallback() {
    super.disconnectedCallback();
    router.removeEventListener('change', this.onRoute);
    document.removeEventListener('pointerdown', this.onOutside);
    removeEventListener('scroll', this.onScroll);
    removeEventListener('focus-search', this.onFocusSearch);
  }
  private onFocusSearch = () => void this.startSearch();
  private async startSearch() {
    this.searching = true;
    await this.updateComplete;
    this.input.focus();
  }
  private stopSearch() {
    this.close();
    this.searching = false;
  }
  private onScroll = () => { this.scrolled = scrollY > 8; };
  private onRoute = () => {
    this.close();
    this.requestUpdate();
    if (location.pathname === '/search') this.value = new URLSearchParams(location.search).get('q') ?? '';
  };
  private onOutside = (event: Event) => { if (!event.composedPath().includes(this)) this.close(); };
  private close() {
    this.settings = false;
    // Results keep their query in view
    this.searching = location.pathname === '/search';
    clearTimeout(this.timer);
    this.inflight?.abort();
    this.open = false;
  }
  private onInput() {
    this.value = this.input.value;
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.suggest(), DEBOUNCE_MS);
  }
  private async suggest() {
    this.inflight?.abort();
    const { signal } = (this.inflight = new AbortController());
    if (!this.value.trim()) { this.suggestions = undefined; return; }
    try {
      const { contents } = await post('music/get_search_suggestions', { input: this.value }, signal);
      if (signal.aborted) return;
      this.suggestions = contents;
      this.open = true;
    } catch { /* suggestions are optional; submitting still works and reports errors */ }
  }
  private submit(event: Event) {
    event.preventDefault();
    const href = this.value.trim() && hrefFor({ searchEndpoint: { query: this.value.trim() } });
    if (href) router.navigate(href);
  }
  private onKeydown(event: KeyboardEvent) {
    if (event.key !== 'Escape' || !(this.open || this.settings || this.searching)) return;
    event.preventDefault();
    const wasTyping = this.open || this.searching;
    this.close();
    if (wasTyping) this.input.focus();
  }
  /** Ids, queue and ratings mean nothing in the other source, so start over. */
  private pick(source: Source) {
    if (source === getSource()) return this.close();
    setSource(source);
    location.assign('/');
  }
  private clear() {
    this.value = '';
    this.suggestions = undefined;
    this.input.focus();
  }

  override render() {
    const source = getSource();
    const option = (value: Source, name: string, hint: string) => html`<button type="button" role="menuitemradio" aria-checked=${source === value ? 'true' : 'false'} @click=${() => this.pick(value)}>
      ${icon('SOURCE', 20)}<span>${name}<small>${hint}</small></span>${source === value ? icon('CHECK', 20) : nothing}</button>`;
    const suggesting = this.open && !!this.suggestions?.length;
    return html`<header class=${this.scrolled || router.watching ? 'solid' : ''} @keydown=${this.onKeydown}>
      <div class="left">
        <button type="button" class="icon-button menu-button" aria-label="Toggle guide" @click=${() => this.dispatchEvent(new Event('toggle-guide'))}>${icon('MENU')}</button>
        <a class="logo" href="/" @click=${(e: MouseEvent) => { if (e.ctrlKey || e.metaKey) return; e.preventDefault(); router.navigate('/'); }}><img src="/icon.svg" alt="Avocado home"><span aria-hidden="true">Avocado</span></a>
      </div>
      <form role="search" class="${suggesting ? 'open' : ''} ${this.searching ? 'searching' : ''}" @submit=${this.submit}>
        <div class="field">${icon('SEARCH', 20)}<button type="button" class="back" aria-label="Close search" @click=${this.stopSearch}>${icon('ARROW_BACK', 20)}</button>
          <input type="search" aria-label="Search" placeholder="Search songs, albums, artists" autocomplete="off" .value=${this.value}
            @input=${this.onInput} @focus=${() => { this.open = !!this.suggestions; }}>
          ${this.value ? html`<button type="button" aria-label="Clear search" @click=${this.clear}>${icon('CLOSE', 18)}</button>` : nothing}</div>
        ${suggesting ? html`<div class="results">${this.suggestions!.map((s) => html`<section>${renderList(s.searchSuggestionsSectionRenderer.contents)}</section>`)}</div>` : nothing}
      </form>
      <div class="right">
        <button type="button" class="icon-button search-button" aria-label="Search" ?hidden=${this.searching} @click=${this.startSearch}>${icon('SEARCH')}</button>
        <button type="button" class="icon-button" aria-label="Settings" aria-haspopup="menu" aria-expanded=${this.settings ? 'true' : 'false'} @click=${() => { this.settings = !this.settings; }}>${icon('MORE_VERT')}</button>
        ${this.settings ? html`<div class="settings" role="menu"><h3>Where responses come from</h3>
          ${option('catalog', 'Catalog', 'Built from the local library')}
          ${option('fixtures', 'Fixtures', 'Recorded YouTube Music responses')}
          ${option('live', 'Live', 'The real YouTube Music API, signed out')}
          <button type="button" role="menuitem" @click=${() => { this.close(); popups.open({ kind: 'shortcuts' }); }}>${icon('KEYBOARD', 20)}<span>Keyboard shortcuts</span></button></div>` : nothing}
      </div>
      ${this.loading ? html`<div class="progress"></div>` : nothing}
    </header>`;
  }
}
customElements.define('ytm-nav-bar', NavBar);
