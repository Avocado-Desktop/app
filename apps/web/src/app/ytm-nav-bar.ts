import { LitElement, css, html, nothing, type PropertyValues } from 'lit';
import { property, query, state } from 'lit/decorators.js';
import type { Source, SuggestionsResponse } from '@sdui/innertube-types';
import { post } from '../api.ts';
import { icon } from '../icons.ts';
import { renderList } from '../registry.ts';
import { hrefFor, router } from '../router.ts';
import { shared } from '../styles/shared.ts';

const DEBOUNCE_MS = 150;

class NavBar extends LitElement {
  @property({ attribute: false }) source: Source = 'catalog';
  @property({ attribute: false }) loading = false;
  @state() private value = '';
  @state() private open = false;
  @state() private scrolled = false;
  @state() private suggestions: SuggestionsResponse['contents'];
  @query('input[type=search]') private input!: HTMLInputElement;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private inflight: AbortController | undefined;

  static override styles = [shared, css`
    header { position: fixed; z-index: 3; inset: 0 0 auto; height: var(--nav-h); display: flex; align-items: center; gap: 16px; padding: 0 20px; }
    header.solid { background: var(--bg); }
    .logo { display: flex; align-items: center; gap: 10px; width: calc(var(--guide-w) + var(--gutter) - 36px); font-size: 20px; font-weight: 800; letter-spacing: -0.02em; }
    .logo img { width: 28px; }
    form { position: relative; flex: 0 1 480px; min-width: 0; }
    .field { display: flex; align-items: center; gap: 12px; height: 42px; padding: 0 14px; border-radius: 8px; background: var(--surface); border: 1px solid var(--line); }
    .field:focus-within { border-color: var(--accent); }
    .field svg { color: var(--muted); }
    input[type='search'] { flex: 1; min-width: 0; background: none; border: 0; outline: 0; }
    input::placeholder { color: var(--muted); opacity: 1; }
    .results { position: absolute; top: calc(100% + 6px); inset-inline: 0; padding: 8px 0; background: var(--surface); border: 1px solid var(--line); border-radius: 8px; box-shadow: 0 12px 32px rgb(0 0 0 / 0.45); }
    .results ytm-list-item { margin: 0 16px; }
    fieldset { display: flex; margin: 0 0 0 auto; padding: 3px; border: 0; border-radius: 8px; background: var(--surface); }
    fieldset label { padding: 6px 12px; border-radius: 6px; font-size: 14px; font-weight: 600; color: var(--muted); cursor: pointer; }
    fieldset label:has(:checked) { background: var(--raised); color: var(--text); }
    fieldset label:has(:focus-visible) { outline: 2px solid var(--accent); }
    .hidden { position: absolute; opacity: 0; pointer-events: none; }
    .progress { position: absolute; inset: auto 0 0; height: 2px; overflow: hidden; }
    .progress::after { content: ''; position: absolute; inset: 0; width: 30%; background: var(--accent); animation: slide 1s infinite linear; }
    @keyframes slide { from { left: -30%; } to { left: 100%; } }
    @media (max-width: 820px) { header { background: var(--bg); padding: 0 12px; gap: 10px; } .logo { width: auto; } .logo span { display: none; } fieldset label { padding: 6px 8px; } }
  `];

  override connectedCallback() {
    super.connectedCallback();
    router.addEventListener('change', this.onRoute);
    document.addEventListener('pointerdown', this.onOutside);
    addEventListener('scroll', this.onScroll, { passive: true });
    this.onRoute();
  }
  override disconnectedCallback() {
    super.disconnectedCallback();
    router.removeEventListener('change', this.onRoute);
    document.removeEventListener('pointerdown', this.onOutside);
    removeEventListener('scroll', this.onScroll);
  }
  override willUpdate(changed: PropertyValues<this>) { if (changed.has('source')) this.suggestions = undefined; }

  private onScroll = () => { this.scrolled = scrollY > 8; };
  private onRoute = () => {
    this.close();
    if (location.pathname === '/search') this.value = new URLSearchParams(location.search).get('q') ?? '';
  };
  private onOutside = (event: Event) => { if (!event.composedPath().includes(this)) this.close(); };
  private close() {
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
    if (event.key !== 'Escape' || !this.open) return;
    event.preventDefault();
    this.close();
    this.input.focus();
  }
  private pick(source: Source) { this.dispatchEvent(new CustomEvent('source-change', { detail: source })); }

  override render() {
    const option = (source: Source, name: string, hint: string) => html`<label title=${hint}>
      <input class="hidden" type="radio" name="source" .checked=${this.source === source} @change=${() => this.pick(source)}>${name}</label>`;
    return html`<header class=${this.scrolled ? 'solid' : ''}>
      <a class="logo" href="/" @click=${(e: MouseEvent) => { if (e.ctrlKey || e.metaKey) return; e.preventDefault(); router.navigate('/'); }}><img src="/icon.svg" alt="Relay home"><span aria-hidden="true">Relay</span></a>
      <form role="search" @submit=${this.submit} @keydown=${this.onKeydown}>
        <div class="field">${icon('SEARCH', 20)}
          <input type="search" aria-label="Search" placeholder="Songs, albums, artists" autocomplete="off" .value=${this.value}
            @input=${this.onInput} @focus=${() => { this.open = !!this.suggestions; }}></div>
        ${this.open && this.suggestions?.length
          ? html`<div class="results">${this.suggestions.map((s) => renderList(s.searchSuggestionsSectionRenderer.contents))}</div>` : nothing}
      </form>
      <fieldset aria-label="Data source">
        ${option('catalog', 'Catalog', 'Responses built from the local library')}
        ${option('fixtures', 'Fixtures', 'Recorded YouTube Music responses')}
      </fieldset>
      ${this.loading ? html`<div class="progress"></div>` : nothing}
    </header>`;
  }
}
customElements.define('ytm-nav-bar', NavBar);
