import { css, html, nothing, type PropertyValues } from 'lit';
import { query, state } from 'lit/decorators.js';
import type { Endpoint, Node, RendererNode } from '@sdui/innertube-types';
import { post } from '../api.ts';
import { dispatch, link } from '../endpoints.ts';
import { hasIcon, icon } from '../icons.ts';
import { popups } from '../popups.ts';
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
    .chips { margin-bottom: 40px; }
    /* Library filters sit closer to the top than other pages' chips */
    .chips:has(> ytm-side-aligned-item) { margin: -20px 0 36px; --chip-h: 32px; }
    .chips > ytm-side-aligned-item { min-height: 44px; --start-pad: 6px 0; }
    @media (max-width: 615px) { .chips:has(> ytm-side-aligned-item) { margin-top: 0; } }
    .list { display: flex; flex-direction: column; gap: var(--shelf-gap, 56px); }
    .list:has(> ytm-item-section) { gap: 0; }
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
    div { display: flex; gap: 12px; overflow-x: auto; scrollbar-width: none; padding: 3px; margin: -3px; }
  `];
  override render() { return html`<div>${renderList(this.data.chips)}</div>`; }
}
register('chipCloudRenderer', 'ytm-chip-cloud', ChipCloud);

class SideAligned extends Renderer<'musicSideAlignedItemRenderer'> {
  static override styles = css`:host { display: flex; flex-wrap: wrap; justify-content: space-between; gap: 12px 24px; } div { min-width: 0; } .start { padding: var(--start-pad, 0); }`;
  override render() { return html`<div class="start">${renderList(this.data.startItems)}</div><div>${renderList(this.data.endItems)}</div>`; }
}
register('musicSideAlignedItemRenderer', 'ytm-side-aligned-item', SideAligned);

/** Opens a list of orderings with a check beside the current one. */
function openOrder(event: MouseEvent, options: { title: string; selected: boolean; endpoint: Endpoint | undefined }[]) {
  const button = event.currentTarget as HTMLElement;
  const box = button.getBoundingClientRect();
  const items = options.map((o) => ({ menuServiceItemRenderer: { text: { runs: [{ text: o.title }] }, serviceEndpoint: o.endpoint, ...(o.selected && { icon: { iconType: 'CHECK' } }) } }));
  popups.openMenu({ menu: { items }, x: box.left, y: box.bottom, anchorTop: box.top, anchorRight: box.right }, button);
}

class SortFilterButton extends Renderer<'musicSortFilterButtonRenderer'> {
  static override styles = [shared, css`
    button { display: flex; align-items: center; gap: 8px; height: 38px; max-width: 272px; padding: 0 12px 0 16px; border: 1px solid var(--line); border-radius: 20px; background: var(--fill); font-size: 14px; font-weight: 500; }
    button:focus-visible { border-radius: 20px; }
  `];
  override render() {
    const { title, menu, accessibility } = this.data;
    const options = menu.musicMultiSelectMenuRenderer.options.map(({ musicMultiSelectMenuItemRenderer: o }) => ({
      title: plain(o.title), selected: plain(o.title) === plain(title), endpoint: o.selectedCommand,
    }));
    return html`<button type="button" aria-haspopup="menu" aria-label=${accessibility?.accessibilityData.label ?? plain(title)}
      @click=${(e: MouseEvent) => openOrder(e, options)}>${plain(title)}${icon('EXPAND', 18)}</button>`;
  }
}
register('musicSortFilterButtonRenderer', 'ytm-sort-filter-button', SortFilterButton);

class SortSubMenu extends Renderer<'sortFilterSubMenuRenderer'> {
  static override styles = [shared, css`button { display: flex; align-items: center; gap: 8px; height: 24px; font-size: 14px; font-weight: 500; color: #f1f1f1; }`];
  override render() {
    const options = this.data.subMenuItems.map((o) => ({ title: o.title, selected: !!o.selected, endpoint: o.navigationEndpoint }));
    return html`<button type="button" aria-haspopup="menu" aria-label=${this.data.accessibility?.accessibilityData.label ?? 'Sort'}
      @click=${(e: MouseEvent) => openOrder(e, options)}>${icon('SORT')}Sort</button>`;
  }
}
register('sortFilterSubMenuRenderer', 'ytm-sort-filter-sub-menu', SortSubMenu);

class Chip extends Renderer<'chipCloudChipRenderer'> {
  static override styles = [shared, css`
    :host { flex: none; }
    button { display: flex; align-items: center; gap: 8px; height: var(--chip-h, 36px); padding: 0 12px; border-radius: var(--chip-r, 8px); background: var(--chip-bg, var(--fill)); color: var(--chip-fg, inherit); font-size: 14px; white-space: nowrap; }
    button:hover { background: var(--chip-hover, var(--fill-strong)); }
    button[aria-pressed='true'] { background: #fff; color: var(--bg); }
  `];
  override render() {
    const { text, isSelected, icon: glyph, navigationEndpoint, onDeselectedCommand } = this.data;
    return html`<button type="button" aria-pressed=${isSelected ? 'true' : 'false'}
      @click=${() => dispatch(isSelected && onDeselectedCommand ? onDeselectedCommand : navigationEndpoint)}>${hasIcon(glyph?.iconType) ? icon(glyph.iconType, 20) : nothing}${plain(text)}</button>`;
  }
}
register('chipCloudChipRenderer', 'ytm-chip', Chip);

const shelfHeading = css`
  .heading { display: flex; align-items: end; gap: 16px; margin-bottom: 16px; }
  .titles { flex: 1; min-width: 0; }
  h2 { font-size: var(--shelf-title, 34px); }
  .strapline { margin-bottom: 2px; }
  @media (max-width: 935px) { h2 { font-size: var(--shelf-title, 24px); } .strapline { font-size: 14px; } }
`;

class CarouselShelf extends Renderer<'musicCarouselShelfRenderer'> {
  @query('.track') private track!: HTMLElement;
  @state() private atStart = true;
  @state() private atEnd = true;
  private resize = new ResizeObserver(() => this.measure());

  static override styles = [shared, shelfHeading, css`
    :host { display: block; min-width: 0; container-type: inline-size; }
    .track {
      --n: 2; --gap: 24px;
      display: grid; grid-auto-flow: column; grid-template-rows: repeat(var(--rows), auto); grid-auto-columns: 160px; gap: 0 var(--gap);
      overflow-x: auto; scroll-snap-type: x proximity; scrollbar-width: none; scroll-behavior: smooth;
    }
    .track > * { scroll-snap-align: start; }
    .track.rows { grid-auto-columns: 88%; }
    .track.buttons { grid-auto-columns: 200px; gap: 16px; }
    @container (min-width: 560px) {
      .track, .track.rows, .track.buttons { grid-auto-columns: calc((100cqi - (var(--n) - 1) * var(--gap)) / var(--n)); }
      .track { --n: 4; } .track.rows { --n: 2; } .track.buttons { --n: 3; --gap: 16px; }
    }
    @container (min-width: 760px) { .track { --n: 5; } .track.buttons { --n: 4; } }
    @container (min-width: 936px) { .track { --n: 6; } .track.rows { --n: 3; } .track.buttons { --n: 5; } }
    @container (min-width: 1240px) { .track { --n: 7; } .track.buttons { --n: 6; } }
    @container (min-width: 1480px) { .track { --n: 8; } .track.rows { --n: 4; } }
    .arrows { display: flex; gap: 16px; }
    .arrows .icon-button { width: 36px; height: 36px; border: 1px solid var(--fill-strong); }
    @media (hover: none) { .arrows { display: none; } }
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
  static override styles = [shared, shelfHeading, css`:host { display: block; --shelf-title: 24px; } .bottom { margin-top: 16px; }`];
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
  static override styles = css`:host { display: block; } .header { margin: 0 16px 16px; }`;
  // The response doesn't ask for it, but playlist rows are always two lines
  override render() {
    return html`${this.data.header ? html`<div class="header">${renderNode(this.data.header)}</div>` : nothing}
      ${renderList(this.data.contents?.map((node) => ('musicResponsiveListItemRenderer' in node
        ? { musicResponsiveListItemRenderer: { flexColumnDisplayStyle: 'TWO_LINE_STACK', ...node.musicResponsiveListItemRenderer } } : node)))}`;
  }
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
    .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(min(100%, var(--col)), 1fr)); gap: 32px 24px; }
    .grid.buttons { gap: 16px; }
    .grid.small { grid-template-columns: repeat(var(--small-cols), minmax(0, 1fr)); gap: 40px var(--small-gap); font-size: 14px; }
  `];
  override render() {
    const buttons = 'musicNavigationButtonRenderer' in (this.data.items[0] ?? {});
    return html`${renderNode(this.data.header)}
      <div class="grid ${buttons ? 'buttons' : this.data.itemSize?.endsWith('SMALL') ? 'small' : ''}" style="--col:${buttons ? 240 : 146}px">${renderList(this.data.items)}</div>`;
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
    :host { display: block; }
    .card { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); border-radius: 8px; overflow: hidden; background: linear-gradient(#ffffff26, #ffffff17); }
    .card.alone { grid-template-columns: 1fr; }
    .main { display: flex; gap: 16px; align-items: center; min-width: 0; padding: 32px 16px; }
    .songs { padding: 8px; background: rgb(0 0 0 / 0.35); --overlay-bg: none; }
    ytm-thumbnail { width: 100px; flex: none; cursor: pointer; }
    h2 { font-size: 24px; margin-bottom: 8px; overflow-wrap: anywhere; }
    .buttons { display: flex; flex-wrap: wrap; gap: 8px 16px; margin-top: 12px; }
    @media (max-width: 935px) { .card { grid-template-columns: 1fr; } .main { padding: 20px 16px; } }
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
      ${contents?.length ? html`<div class="songs">${renderList(contents)}</div>` : nothing}
    </div>`;
  }
}
register('musicCardShelfRenderer', 'ytm-card-shelf', CardShelf);

class Tastebuilder extends Renderer<'musicTastebuilderShelfRenderer'> {
  static override styles = [shared, css`
    :host { display: flex; flex-wrap: wrap; align-items: center; gap: 16px 32px; padding: 24px; border-radius: 8px; background: var(--fill); }
    div { flex: 1 1 240px; }
    h2 { font-size: 24px; margin-bottom: 6px; }
  `];
  override render() {
    return html`<div><h2>${renderText(this.data.primaryText)}</h2><p class="muted">${renderText(this.data.secondaryText)}</p></div>
      ${renderNode(this.data.actionButton as Node<'buttonRenderer'> | undefined)}`;
  }
}
register('musicTastebuilderShelfRenderer', 'ytm-tastebuilder-shelf', Tastebuilder);
