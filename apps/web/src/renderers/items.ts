import { css, html, nothing } from 'lit';
import { dispatch, link } from '../endpoints.ts';
import { hasIcon, icon } from '../icons.ts';
import { library } from '../library-store.ts';
import { player } from '../player-store.ts';
import { popups } from '../popups.ts';
import { likeButtonOf } from '../ratings.ts';
import { Renderer, register, renderList, renderNode } from '../registry.ts';
import { StoreController } from '../store-controller.ts';
import { shared } from '../styles/shared.ts';
import { plain, renderText } from '../text.ts';

/** Shows its play button when the parent sets --overlay to 1 (on hover), and while its song is on. */
class ThumbnailOverlay extends Renderer<'musicItemThumbnailOverlayRenderer'> {
  static override styles = [shared, css`
    :host { position: absolute; inset: 0; display: flex; pointer-events: none; opacity: var(--overlay, 0); transition: opacity 0.15s; border-radius: inherit; }
    :host([active]), :host(:focus-within) { opacity: 1; }
    :host([corner]) { background: linear-gradient(rgb(0 0 0 / 0.5), transparent 40%); }
    :host(:not([corner])) { background: rgb(0 0 0 / 0.6); --play-bg: none; --play-size: 100%; }
    div { pointer-events: auto; }
    .corner { margin: auto 12px 12px auto; }
    .center { flex: 1; }
    .center > * { height: 100%; }
    @media (hover: none) { :host([corner]) { opacity: 1; } }
  `];
  override render() {
    const corner = !!this.data.contentPosition?.endsWith('BOTTOM_RIGHT');
    this.toggleAttribute('corner', corner);
    return html`<div class=${corner ? 'corner' : 'center'}>${renderNode(this.data.content)}</div>`;
  }
}
register('musicItemThumbnailOverlayRenderer', 'ytm-thumbnail-overlay', ThumbnailOverlay);

class TwoRowItem extends Renderer<'musicTwoRowItemRenderer'> {
  static override styles = [shared, css`
    :host { display: block; min-width: 0; }
    .art { position: relative; margin-bottom: 16px; cursor: pointer; border-radius: 8px; overflow: hidden; }
    .art.circle { border-radius: 50%; }
    .art.circle ~ .text { text-align: center; }
    .item:hover, .item:focus-within { --overlay: 1; }
    .subtitle ytm-inline-badge { margin-right: 2px; }
    .wide ytm-thumbnail { aspect-ratio: 16 / 9; }
    .item { position: relative; }
    ytm-menu { position: absolute; top: 4px; right: 4px; opacity: var(--overlay, 0); --menu-size: 36px; --menu-hover: rgb(0 0 0 / 0.6); }
    .title { font-weight: 500; }
    .title, .subtitle { display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; overflow: hidden; }
    .subtitle { margin-top: 3px; }
    @media (hover: none) { ytm-menu { opacity: 1; } }
  `];
  override render() {
    const d = this.data;
    const circle = d.thumbnailRenderer.musicThumbnailRenderer.thumbnailCrop === 'MUSIC_THUMBNAIL_CROP_CIRCLE';
    const wide = d.aspectRatio?.includes('16_9');
    return html`<div class="item" @contextmenu=${(e: MouseEvent) => popups.contextMenu(e, d.menu)}>
      <div class="art ${wide ? 'wide' : ''} ${circle ? 'circle' : ''}" @click=${() => dispatch(d.navigationEndpoint)}>
        ${renderNode(d.thumbnailRenderer)}${renderNode(d.thumbnailOverlay)}
      </div>
      ${renderNode(d.menu)}
      <div class="text">
        <div class="title">${renderText(d.title)}</div>
        <div class="subtitle muted">${renderList(d.subtitleBadges)} ${renderText(d.subtitle)}</div>
      </div>
    </div>`;
  }
}
register('musicTwoRowItemRenderer', 'ytm-two-row-item', TwoRowItem);

/** The server picks between a table row and two stacked lines. Narrow containers always stack. */
class ListItem extends Renderer<'musicResponsiveListItemRenderer'> {
  static override styles = [shared, css`
    :host { display: block; container-type: inline-size; min-width: 0; }
    .row { position: relative; display: flex; align-items: center; gap: 16px; height: var(--row-h, 64px); padding: 0 8px; border-radius: 4px; }
    .row:hover, .row:focus-within { --overlay: 1; }
    .row.clickable { cursor: pointer; }
    .lead { position: relative; width: 48px; height: 48px; flex: none; display: grid; place-items: center; border-radius: 2px; overflow: hidden; --thumb-radius: 2px; }
    .lead.circle { border-radius: 50%; }
    .lead ytm-thumbnail { width: 100%; }
    .index { font-weight: 500; }
    .columns { flex: 1; min-width: 0; display: grid; gap: 4px; }
    .title { font-weight: 500; }
    .second { font-size: 14px; }
    .tall .second { font-size: 16px; }
    .tall { height: 80px; }
    .tall .lead { width: 56px; height: 56px; }
    .numbered { height: 76px; }
    .end { display: flex; align-items: center; justify-content: end; gap: 8px; flex: none; }
    .fixed { min-width: 44px; text-align: right; font-variant-numeric: tabular-nums; }
    ytm-menu { display: none; }
    .row:hover ytm-menu, .row:focus-within ytm-menu { display: inline-flex; }
    .liked { padding: 0 10px; }
    .row:hover .liked, .row:focus-within .liked { display: none; }
    .table .wide-only { display: none; }
    @media (hover: none) { ytm-menu { display: inline-flex; } .liked { display: none; } }
    @container (max-width: 480px) { .row { --menu-size: 36px; } .end .fixed { display: none; } }
    @container (min-width: 640px) {
      .table { height: 49px; border-bottom: 1px solid var(--line); border-radius: 0; }
      .table .lead { width: 32px; height: 32px; margin-right: 8px; }
      .table .columns { grid-auto-flow: column; grid-auto-columns: minmax(0, 1fr); grid-template-columns: minmax(0, 2.1fr); gap: 16px; }
      .table .wide-only { display: block; }
      .table .second { font-size: 16px; }
      .table .stacked-only { display: none; }
      .table .end { width: 172px; }
    }
  `];
  constructor() {
    super();
    new StoreController(this, player);
    new StoreController(this, library);
  }
  override render() {
    const d = this.data;
    const [title, ...others] = d.flexColumns.map((c) => c.musicResponsiveListItemFlexColumnRenderer.text).filter((t) => plain(t));
    const videoId = d.playlistItemData?.videoId;
    const circle = d.thumbnail?.musicThumbnailRenderer.thumbnailCrop === 'MUSIC_THUMBNAIL_CROP_CIRCLE';
    const rating = videoId ? likeButtonOf(d.menu, videoId) : undefined;
    // Album tracks: a number where others have a picture
    const numbered = !!d.index && !d.thumbnail;
    const stacked = numbered || !!d.flexColumnDisplayStyle;
    const shape = [stacked ? 'stacked' : 'table', d.itemHeight?.endsWith('TALL') ? 'tall' : '', numbered ? 'numbered' : '', d.navigationEndpoint ? 'clickable' : ''].join(' ');
    return html`
      <div class="row ${shape}" @click=${() => dispatch(d.navigationEndpoint)} @contextmenu=${(e: MouseEvent) => popups.contextMenu(e, d.menu)}>
        ${d.thumbnail || d.index ? html`<div class="lead ${circle ? 'circle' : ''}">
          ${d.thumbnail ? renderNode(d.thumbnail) : html`<span class="index muted">${plain(d.index)}</span>`}
          ${renderNode(d.overlay)}
        </div>` : nothing}
        <div class="columns">
          <div class="title clip">${title && d.navigationEndpoint && !title.runs?.[0]?.navigationEndpoint ? link(d.navigationEndpoint, plain(title)) : renderText(title)}</div>
          ${others.length ? html`<div class="second muted clip stacked-only">${renderList(d.badges)} ${others.map((t, i) => html`${i ? ' • ' : ''}${renderText(t)}`)}</div>` : nothing}
          ${stacked ? nothing : others.map((t, i) => html`<div class="second muted clip wide-only">${i ? nothing : renderList(d.badges)} ${renderText(t)}</div>`)}
        </div>
        <div class="end">
          ${rating && library.status(rating) === 'LIKE' ? html`<span class="liked" role="img" aria-label="Liked">${icon('LIKE_ON', 18)}</span>` : nothing}
          ${d.menu ? html`<ytm-menu .data=${d.menu.menuRenderer} .videoId=${videoId} ?ratings=${!!videoId}></ytm-menu>` : nothing}
          ${d.fixedColumns?.map((c) => html`<div class="fixed muted">${renderText(c.musicResponsiveListItemFixedColumnRenderer.text)}</div>`)}
        </div>
      </div>`;
  }
}
register('musicResponsiveListItemRenderer', 'ytm-list-item', ListItem);

const argb = (n: number) => `#${(n & 0xffffff).toString(16).padStart(6, '0')}`;

class NavigationButton extends Renderer<'musicNavigationButtonRenderer'> {
  static override styles = [shared, css`
    :host { display: block; }
    .nav { display: flex; align-items: center; gap: 12px; height: 48px; padding: 0 16px; border-radius: 6px; background: var(--fill); font-weight: 500; overflow: hidden; }
    .nav.stripe { border-left: 6px solid var(--stripe); }
    .nav:hover { background: var(--fill-strong); }
  `];
  override render() {
    const { solid, iconStyle, buttonText, clickCommand } = this.data;
    const glyph = iconStyle?.icon.iconType;
    if (solid) this.style.setProperty('--stripe', argb(solid.leftStripeColor));
    return link(clickCommand, html`${hasIcon(glyph) ? icon(glyph) : nothing}<span class="clip">${plain(buttonText)}</span>`, solid ? 'nav stripe' : 'nav');
  }
}
register('musicNavigationButtonRenderer', 'ytm-navigation-button', NavigationButton);

class SearchSuggestion extends Renderer<'searchSuggestionRenderer'> {
  static override styles = [shared, css`
    .option { display: flex; align-items: center; gap: 16px; height: 48px; padding: 0 16px; }
    .option:hover, .option:focus-visible { background: var(--fill); }
    svg { color: var(--muted); }
    span { white-space: pre-wrap; }
  `];
  override render() {
    return link(this.data.navigationEndpoint, html`${icon('SEARCH', 20)}<span>${renderText(this.data.suggestion)}</span>`, 'option');
  }
}
register('searchSuggestionRenderer', 'ytm-search-suggestion', SearchSuggestion);
