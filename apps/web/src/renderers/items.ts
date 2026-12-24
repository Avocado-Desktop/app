import { css, html, nothing } from 'lit';
import { dispatch, link } from '../endpoints.ts';
import { hasIcon, icon } from '../icons.ts';
import { player } from '../player-store.ts';
import { Renderer, register, renderNode } from '../registry.ts';
import { StoreController } from '../store-controller.ts';
import { shared } from '../styles/shared.ts';
import { plain, renderText, thumbUrl } from '../text.ts';

/** Shows its play button when the parent sets --overlay to 1 (on hover), or always on touch screens. */
class ThumbnailOverlay extends Renderer<'musicItemThumbnailOverlayRenderer'> {
  static override styles = [shared, css`
    :host { position: absolute; inset: 0; display: flex; pointer-events: none; opacity: var(--overlay, 0); transition: opacity 0.15s; border-radius: var(--radius); }
    :host([active]), :host(:focus-within) { opacity: 1; }
    .corner { margin: auto 8px 8px auto; }
    .center { margin: auto; --play-size: 34px; }
    div { pointer-events: auto; }
    @media (hover: none) { :host { opacity: 1; } }
  `];
  override render() {
    const corner = this.data.contentPosition?.endsWith('BOTTOM_RIGHT');
    return html`<div class=${corner ? 'corner' : 'center'}>${renderNode(this.data.content)}</div>`;
  }
}
register('musicItemThumbnailOverlayRenderer', 'ytm-thumbnail-overlay', ThumbnailOverlay);

class TwoRowItem extends Renderer<'musicTwoRowItemRenderer'> {
  static override styles = [shared, css`
    :host { display: block; min-width: 0; }
    .art { position: relative; margin-bottom: 10px; cursor: pointer; }
    .art:hover, .art:focus-within { --overlay: 1; }
    .wide ytm-thumbnail { aspect-ratio: 16 / 9; }
    .title { font-weight: 600; }
    .title, .subtitle { display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; overflow: hidden; }
    .subtitle { font-size: 14px; }
    .centered { text-align: center; }
  `];
  override render() {
    const d = this.data;
    const thumb = d.thumbnailRenderer.musicThumbnailRenderer;
    const circle = thumb.thumbnailCrop === 'MUSIC_THUMBNAIL_CROP_CIRCLE';
    const wide = d.aspectRatio?.includes('16_9');
    return html`
      <div class="art ${wide ? 'wide' : ''}" @click=${() => dispatch(d.navigationEndpoint)}>
        ${renderNode(d.thumbnailRenderer)}${renderNode(d.thumbnailOverlay)}
      </div>
      <div class=${circle ? 'centered' : ''}>
        <div class="title">${renderText(d.title)}</div>
        <div class="subtitle muted">${renderText(d.subtitle)}</div>
      </div>`;
  }
}
register('musicTwoRowItemRenderer', 'ytm-two-row-item', TwoRowItem);

/** One table-like row. Columns sit side by side when there's room and stack when there isn't. */
class ListItem extends Renderer<'musicResponsiveListItemRenderer'> {
  static override styles = [shared, css`
    :host { display: block; container-type: inline-size; min-width: 0; }
    .row { display: flex; align-items: center; gap: 14px; min-height: 60px; padding: 6px 8px; margin: 0 -8px; border-radius: var(--radius); }
    .row:hover { background: var(--surface); }
    .row:hover, .row:focus-within { --overlay: 1; }
    .row.clickable { cursor: pointer; }
    :host([active]) .title { color: var(--accent); }
    .lead { position: relative; width: 46px; height: 46px; flex: none; display: grid; place-items: center; }
    .lead ytm-thumbnail { width: 100%; }
    .index { font-variant-numeric: tabular-nums; }
    .row:hover .index, .row:focus-within .index, :host([active]) .index { visibility: hidden; }
    .columns { flex: 1; min-width: 0; }
    .title { font-weight: 600; }
    .other { font-size: 14px; }
    .fixed { font-size: 14px; font-variant-numeric: tabular-nums; }
    @container (min-width: 640px) {
      .columns { display: grid; grid-auto-flow: column; grid-auto-columns: minmax(0, 1fr); gap: 20px; align-items: center; }
      .columns .title { grid-column: span 1; }
    }
  `];
  constructor() {
    super();
    new StoreController(this, player);
  }
  override render() {
    const d = this.data;
    const [title, ...others] = d.flexColumns.map((c) => c.musicResponsiveListItemFlexColumnRenderer.text).filter((t) => plain(t));
    this.toggleAttribute('active', !!d.playlistItemData && d.playlistItemData.videoId === player.current?.videoId);
    return html`
      <div class="row ${d.navigationEndpoint ? 'clickable' : ''}" @click=${() => dispatch(d.navigationEndpoint)}>
        ${d.thumbnail || d.index ? html`<div class="lead">
          ${d.thumbnail ? renderNode(d.thumbnail) : html`<span class="index muted">${plain(d.index)}</span>`}
          ${renderNode(d.overlay)}
        </div>` : nothing}
        <div class="columns">
          <div class="title clip">${title && d.navigationEndpoint && !title.runs?.[0]?.navigationEndpoint ? link(d.navigationEndpoint, plain(title)) : renderText(title)}</div>
          ${others.map((t) => html`<div class="other muted clip">${renderText(t)}</div>`)}
        </div>
        ${d.fixedColumns?.map((c) => html`<div class="fixed muted">${renderText(c.musicResponsiveListItemFixedColumnRenderer.text)}</div>`)}
      </div>`;
  }
}
register('musicResponsiveListItemRenderer', 'ytm-list-item', ListItem);

const argb = (n: number) => `#${(n & 0xffffff).toString(16).padStart(6, '0')}`;

class NavigationButton extends Renderer<'musicNavigationButtonRenderer'> {
  static override styles = [shared, css`
    :host { display: block; }
    .nav { display: flex; align-items: center; gap: 12px; height: 56px; padding: 0 16px; border-radius: var(--radius); background: var(--surface); font-weight: 600; }
    .nav:hover { background: var(--raised); text-decoration: none; }
    .swatch { width: 14px; height: 14px; border-radius: 50%; flex: none; }
  `];
  override render() {
    const { solid, iconStyle, buttonText, clickCommand } = this.data;
    const glyph = iconStyle?.icon.iconType;
    return link(clickCommand, html`
      ${solid ? html`<span class="swatch" style="background:${argb(solid.leftStripeColor)}"></span>` : nothing}
      ${hasIcon(glyph) ? icon(glyph) : nothing}<span class="clip">${plain(buttonText)}</span>`, 'nav');
  }
}
register('musicNavigationButtonRenderer', 'ytm-navigation-button', NavigationButton);

class SearchSuggestion extends Renderer<'searchSuggestionRenderer'> {
  static override styles = [shared, css`
    .option { display: flex; align-items: center; gap: 14px; min-height: 42px; padding: 0 16px; }
    .option:hover, .option:focus-visible { background: var(--raised); text-decoration: none; }
    svg { color: var(--muted); }
    span { white-space: pre-wrap; }
  `];
  override render() {
    return link(this.data.navigationEndpoint, html`${icon('SEARCH', 18)}<span>${renderText(this.data.suggestion)}</span>`, 'option');
  }
}
register('searchSuggestionRenderer', 'ytm-search-suggestion', SearchSuggestion);

class QueueItemElement extends Renderer<'playlistPanelVideoRenderer'> {
  constructor() {
    super();
    new StoreController(this, player);
  }
  static override styles = [shared, css`
    :host { display: block; }
    button { display: flex; align-items: center; gap: 12px; width: 100%; padding: 6px 16px; }
    button:hover { background: var(--raised); }
    :host([active]) button { background: var(--raised); }
    :host([active]) .title { color: var(--accent); }
    img { width: 42px; height: 42px; object-fit: cover; border-radius: 4px; flex: none; }
    .text { flex: 1; min-width: 0; }
    .title { font-weight: 600; }
    .small { font-size: 14px; font-variant-numeric: tabular-nums; }
  `];
  override render() {
    const d = this.data;
    const active = player.current === d;
    this.toggleAttribute('active', active);
    return html`<button type="button" aria-current=${active ? 'true' : 'false'} @click=${() => player.jump(d)}>
      <img src=${thumbUrl(d.thumbnail.thumbnails, 80) ?? ''} alt="" loading="lazy">
      <span class="text"><div class="title clip">${plain(d.title)}</div><div class="small muted clip">${plain(d.shortBylineText)}</div></span>
      <span class="small muted">${plain(d.lengthText)}</span>
    </button>`;
  }
}
register('playlistPanelVideoRenderer', 'ytm-queue-item', QueueItemElement);
