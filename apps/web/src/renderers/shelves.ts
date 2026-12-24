import { css, html, nothing, type PropertyValues } from 'lit';
import { query, state } from 'lit/decorators.js';
import type { Node, RendererNode } from '@sdui/innertube-types';
import { post } from '../api.ts';
import { dispatch, link } from '../endpoints.ts';
import { icon } from '../icons.ts';
import { Renderer, register, renderList, renderNode } from '../registry.ts';
import { shared } from '../styles/shared.ts';
import { plain, renderText } from '../text.ts';

/** A page's vertical stack of shelves. Asks the server for more as the end scrolls near. */
class SectionList extends Renderer<'sectionListRenderer'> {
  @state() private contents: RendererNode[] = [];
  @state() private failed = false;
  @query('.more') private more?: HTMLElement;
  private continuation: string | undefined;
  private busy = false;
  private observer = new IntersectionObserver((entries) => {
    if (entries.some((e) => e.isIntersecting)) void this.loadMore();
  }, { rootMargin: '600px' });

  static override styles = [shared, css`
    :host { display: block; }
    .chips { margin-bottom: 28px; }
    .list { display: flex; flex-direction: column; gap: 44px; }
    .list:has(> ytm-item-section) { gap: 12px; }
    .more { min-height: 1px; padding-top: 24px; }
  `];
  override willUpdate(changed: PropertyValues<this>) {
    if (!changed.has('data')) return;
    this.contents = this.data.contents ?? [];
    this.continuation = this.data.continuations?.[0]?.nextContinuationData?.continuation;
    this.failed = false;
  }
  override updated() { this.watch(); }
  override connectedCallback() {
    super.connectedCallback();
    if (this.hasUpdated) this.watch();
  }
  override disconnectedCallback() {
    super.disconnectedCallback();
    this.observer.disconnect();
  }
  /** Re-observing makes the observer report again, in case the end is still in view after a load. */
  private watch() {
    this.observer.disconnect();
    if (this.more && this.continuation && !this.failed) this.observer.observe(this.more);
  }
  private async loadMore() {
    const { data, continuation } = this;
    if (this.busy || !continuation) return;
    this.busy = true;
    try {
      const response = await post('browse', { continuation });
      if (this.data !== data) return; // navigated away meanwhile
      const page = response.continuationContents?.sectionListContinuation;
      this.continuation = page?.continuations?.[0]?.nextContinuationData?.continuation;
      this.contents = [...this.contents, ...(page?.contents ?? [])];
    } catch {
      if (this.data === data) this.failed = true;
    } finally {
      this.busy = false;
      this.requestUpdate();
    }
  }
  override render() {
    return html`
      ${this.data.header ? html`<div class="chips">${renderNode(this.data.header)}</div>` : nothing}
      <div class="list">${renderList(this.contents)}</div>
      <div class="more">${this.failed
        ? html`<button type="button" class="pill" @click=${() => { this.failed = false; void this.loadMore(); }}>Couldn’t load more. Try again</button>` : nothing}</div>`;
  }
}
register('sectionListRenderer', 'ytm-section-list', SectionList);

class ChipCloud extends Renderer<'chipCloudRenderer'> {
  static override styles = [shared, css`
    div { display: flex; gap: 8px; overflow-x: auto; scrollbar-width: none; padding: 3px; margin: -3px; }
  `];
  override render() { return html`<div>${renderList(this.data.chips)}</div>`; }
}
register('chipCloudRenderer', 'ytm-chip-cloud', ChipCloud);

class Chip extends Renderer<'chipCloudChipRenderer'> {
  static override styles = [shared, css`
    :host { flex: none; }
    button { height: 36px; padding: 0 14px; border-radius: var(--radius); background: var(--surface); font-weight: 600; }
    button:hover { background: var(--raised); }
    button[aria-pressed='true'] { background: var(--text); color: var(--bg); }
  `];
  override render() {
    const { text, isSelected, navigationEndpoint, onDeselectedCommand } = this.data;
    return html`<button type="button" aria-pressed=${isSelected ? 'true' : 'false'}
      @click=${() => dispatch(isSelected && onDeselectedCommand ? onDeselectedCommand : navigationEndpoint)}>${plain(text)}</button>`;
  }
}
register('chipCloudChipRenderer', 'ytm-chip', Chip);

const shelfHeading = css`
  .heading { display: flex; align-items: end; gap: 12px; margin-bottom: 16px; }
  .titles { flex: 1; min-width: 0; }
  h2 { font-size: 24px; }
  .strapline { font-size: 14px; }
`;

class CarouselShelf extends Renderer<'musicCarouselShelfRenderer'> {
  @query('.track') private track!: HTMLElement;
  @state() private atStart = true;
  @state() private atEnd = true;
  private resize = new ResizeObserver(() => this.measure());

  static override styles = [shared, shelfHeading, css`
    :host { display: block; min-width: 0; }
    .track {
      display: grid; grid-auto-flow: column; grid-template-rows: repeat(var(--rows), auto); grid-auto-columns: 176px; gap: 20px;
      overflow-x: auto; scroll-snap-type: x proximity; scrollbar-width: none; scroll-behavior: smooth; padding: 4px; margin: -4px;
    }
    .track > * { scroll-snap-align: start; scroll-margin-left: 4px; }
    .track.rows { grid-auto-columns: min(100%, 380px); gap: 2px 32px; padding-inline: 8px; margin-inline: -8px; }
    .track.buttons { grid-auto-columns: 208px; gap: 12px; }
    .arrows { display: flex; }
    @media (hover: none) { .arrows { display: none; } }
    @media (max-width: 600px) { .track { grid-auto-columns: 144px; gap: 14px; } .track.rows { grid-auto-columns: 88%; } }
  `];
  override firstUpdated() { this.resize.observe(this.track); }
  override updated(changed: PropertyValues<this>) { if (changed.has('data')) this.measure(); }
  override disconnectedCallback() {
    super.disconnectedCallback();
    this.resize.disconnect();
  }
  override connectedCallback() {
    super.connectedCallback();
    if (this.hasUpdated) this.resize.observe(this.track);
  }
  private measure() {
    const { scrollLeft, scrollWidth, clientWidth } = this.track;
    this.atStart = scrollLeft <= 2;
    this.atEnd = scrollLeft + clientWidth >= scrollWidth - 2;
  }
  private page(direction: number) { this.track.scrollBy({ left: direction * this.track.clientWidth * 0.85 }); }
  override render() {
    const { header, contents, numItemsPerColumn } = this.data;
    const h = header?.musicCarouselShelfBasicHeaderRenderer;
    const first = contents[0] ?? {};
    const kind = 'musicResponsiveListItemRenderer' in first ? 'rows' : 'musicNavigationButtonRenderer' in first ? 'buttons' : '';
    return html`
      <div class="heading">
        <div class="titles">
          ${h?.strapline ? html`<div class="strapline muted">${renderText(h.strapline)}</div>` : nothing}
          <h2>${renderText(h?.title)}</h2>
        </div>
        ${renderNode(h?.moreContentButton)}
        ${this.atStart && this.atEnd ? nothing : html`<div class="arrows">
          <button type="button" class="icon-button" aria-label="Scroll back" ?disabled=${this.atStart} @click=${() => this.page(-1)}>${icon('CHEVRON_LEFT')}</button>
          <button type="button" class="icon-button" aria-label="Scroll forward" ?disabled=${this.atEnd} @click=${() => this.page(1)}>${icon('CHEVRON_RIGHT')}</button>
        </div>`}
      </div>
      <div class="track ${kind}" style="--rows:${Math.min(Number(numItemsPerColumn) || 1, contents.length || 1)}" @scroll=${this.measure}>${renderList(contents)}</div>`;
  }
}
register('musicCarouselShelfRenderer', 'ytm-carousel-shelf', CarouselShelf);

class Shelf extends Renderer<'musicShelfRenderer'> {
  static override styles = [shared, shelfHeading, css`:host { display: block; } .bottom { margin-top: 12px; }`];
  override render() {
    const { title, contents, bottomText, bottomEndpoint } = this.data;
    return html`
      ${title ? html`<div class="heading"><h2>${renderText(title)}</h2></div>` : nothing}
      ${renderList(contents)}
      ${bottomText && bottomEndpoint ? html`<div class="bottom">${link(bottomEndpoint, plain(bottomText), 'pill')}</div>` : nothing}`;
  }
}
register('musicShelfRenderer', 'ytm-shelf', Shelf);

class PlaylistShelf extends Renderer<'musicPlaylistShelfRenderer'> {
  static override styles = css`:host { display: block; }`;
  override render() { return renderList(this.data.contents); }
}
register('musicPlaylistShelfRenderer', 'ytm-playlist-shelf', PlaylistShelf);

class ItemSection extends Renderer<'itemSectionRenderer'> {
  static override styles = css`:host { display: block; }`;
  override render() { return renderList(this.data.contents); }
}
register('itemSectionRenderer', 'ytm-item-section', ItemSection);

class Grid extends Renderer<'gridRenderer'> {
  static override styles = [shared, css`
    :host { display: block; }
    .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(min(100%, var(--col)), 1fr)); gap: 28px 20px; }
    .grid.buttons { gap: 12px; }
  `];
  override render() {
    const buttons = 'musicNavigationButtonRenderer' in (this.data.items[0] ?? {});
    return html`${renderNode(this.data.header)}
      <div class="grid ${buttons ? 'buttons' : ''}" style="--col:${buttons ? 220 : 160}px">${renderList(this.data.items)}</div>`;
  }
}
register('gridRenderer', 'ytm-grid', Grid);

class GridHeader extends Renderer<'gridHeaderRenderer'> {
  static override styles = [shared, css`h1 { font-size: 34px; margin-bottom: 24px; }`];
  override render() { return html`<h1>${renderText(this.data.title)}</h1>`; }
}
register('gridHeaderRenderer', 'ytm-grid-header', GridHeader);

class CardShelf extends Renderer<'musicCardShelfRenderer'> {
  static override styles = [shared, css`
    :host { display: block; background: var(--surface); border-radius: 10px; padding: 24px; }
    .card { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); gap: 32px; align-items: center; }
    .card.alone { grid-template-columns: 1fr; }
    .main { display: flex; gap: 20px; align-items: center; min-width: 0; }
    ytm-thumbnail { width: 128px; flex: none; cursor: pointer; }
    h2 { font-size: 28px; overflow-wrap: anywhere; }
    .buttons { display: flex; flex-wrap: wrap; gap: 8px; margin-top: 14px; }
    @media (max-width: 1000px) { .card { grid-template-columns: 1fr; } ytm-thumbnail { width: 96px; } }
  `];
  override render() {
    const { thumbnail, title, subtitle, contents, buttons, onTap } = this.data;
    return html`<div class="card ${contents?.length ? '' : 'alone'}">
      <div class="main">
        <ytm-thumbnail .data=${thumbnail.musicThumbnailRenderer} @click=${() => dispatch(onTap)}></ytm-thumbnail>
        <div>
          <h2>${renderText(title)}</h2><div class="muted">${renderText(subtitle)}</div>
          <div class="buttons">${renderList(buttons)}</div>
        </div>
      </div>
      ${contents?.length ? html`<div>${renderList(contents)}</div>` : nothing}
    </div>`;
  }
}
register('musicCardShelfRenderer', 'ytm-card-shelf', CardShelf);

class Tastebuilder extends Renderer<'musicTastebuilderShelfRenderer'> {
  static override styles = [shared, css`
    :host { display: flex; flex-wrap: wrap; align-items: center; gap: 16px 32px; padding: 24px; border-radius: 10px; background: var(--surface); }
    div { flex: 1 1 240px; }
    h2 { font-size: 22px; }
  `];
  override render() {
    return html`<div><h2>${renderText(this.data.primaryText)}</h2><p class="muted">${renderText(this.data.secondaryText)}</p></div>
      ${renderNode(this.data.actionButton as Node<'buttonRenderer'> | undefined)}`;
  }
}
register('musicTastebuilderShelfRenderer', 'ytm-tastebuilder-shelf', Tastebuilder);
