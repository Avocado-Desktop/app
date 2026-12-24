import { css, html, nothing } from 'lit';
import { state } from 'lit/decorators.js';
import { popups } from '../popups.ts';
import { Renderer, register, renderList, renderNode } from '../registry.ts';
import { shared } from '../styles/shared.ts';
import { plain, renderText, thumbUrl } from '../text.ts';

const LONG = 200;
class DescriptionShelf extends Renderer<'musicDescriptionShelfRenderer'> {
  @state() private open = false;
  static override styles = [shared, css`
    :host { display: block; }
    h2 { font-size: var(--shelf-title, 24px); margin-bottom: 8px; }
    .body { max-width: 72ch; white-space: pre-wrap; margin-top: 8px; font-size: 14px; line-height: 1.4; }
    .body.closed { display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 3; overflow: hidden; }
    .toggle { margin-top: 10px; font-size: 14px; font-weight: 500; text-transform: uppercase; }
    .teaser { display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; overflow: hidden; width: 100%; text-align: center; color: var(--muted); }
    .footer { margin-top: 16px; font-size: 14px; }
  `];
  override render() {
    const { header, subheader, description, footer, maxCollapsedLines, shelfStyle } = this.data;
    if (shelfStyle === 'MUSIC_SHELF_STYLE_OPEN_DIALOG_ON_CLICK') {
      return html`<button type="button" class="teaser" @click=${() => popups.open({ kind: 'text', title: 'Description', body: description })}>${plain(description)}</button>`;
    }
    const long = maxCollapsedLines !== 0 && plain(description).length > LONG;
    return html`
      ${header ? html`<h2>${renderText(header)}</h2>` : nothing}
      ${subheader ? html`<div class="muted">${renderText(subheader)}</div>` : nothing}
      <div class="body ${long && !this.open ? 'closed' : ''}">${renderText(description)}</div>
      ${long ? html`<button type="button" class="toggle" aria-expanded=${this.open ? 'true' : 'false'} @click=${() => { this.open = !this.open; }}>${this.open ? 'Less' : 'More'}</button>` : nothing}
      ${footer ? html`<div class="footer muted">${renderText(footer)}</div>` : nothing}`;
  }
}
register('musicDescriptionShelfRenderer', 'ytm-description-shelf', DescriptionShelf);

/** Playlist and album header: the left column of the two-column page. */
class ResponsiveHeader extends Renderer<'musicResponsiveHeaderRenderer'> {
  static override styles = [shared, css`
    :host { display: grid; justify-items: center; text-align: center; }
    ytm-thumbnail { width: min(100% - 16px, 245px); --thumb-radius: 12px; }
    .by { margin-bottom: 16px; }
    .owner { margin: 4px 0 12px; font-size: 12px; }
    h1 { font-size: 28px; margin: 16px 0 8px; overflow-wrap: anywhere; }
    .description { margin-top: 8px; width: 100%; }
    .buttons { display: flex; align-items: center; gap: 32px; margin-top: 16px; --play-size: 64px; --play-bg: #fff; --play-fg: #030303; --play-grow: 1.04; --menu-bg: var(--fill); }
  `];
  override render() {
    const d = this.data;
    const owner = d.facepile?.avatarStackViewModel.text?.content;
    return html`
      ${d.straplineTextOne ? html`<div class="by">${renderText(d.straplineTextOne)}</div>` : nothing}
      ${renderNode(d.thumbnail)}
      <h1>${renderText(d.title)}</h1>
      ${owner ? html`<div class="owner">${owner}</div>` : nothing}
      <div class="muted">${renderText(d.subtitle)}</div>
      <div class="muted">${renderText(d.secondSubtitle)}</div>
      ${d.description ? html`<div class="description">${renderNode(d.description)}</div>` : nothing}
      <div class="buttons">${renderList(d.buttons)}</div>`;
  }
}
register('musicResponsiveHeaderRenderer', 'ytm-responsive-header', ResponsiveHeader);

class PageHeader extends Renderer<'musicHeaderRenderer'> {
  static override styles = [shared, css`:host { display: block; margin-bottom: 40px; } h1 { font-size: 34px; }`];
  override render() { return html`<h1>${renderText(this.data.title)}</h1>`; }
}
register('musicHeaderRenderer', 'ytm-header', PageHeader);

class ImmersiveHeader extends Renderer<'musicImmersiveHeaderRenderer'> {
  static override styles = [shared, css`
    :host { display: block; position: relative; margin: calc(-1 * var(--page-top)) calc(-1 * var(--gutter)) 56px; }
    .image { position: absolute; inset: 0 0 0 calc(-1 * var(--bleed, 0px)); mask-image: linear-gradient(#000 40%, transparent); }
    img { width: 100%; height: 100%; object-fit: cover; object-position: 50% 20%; opacity: 0.75; }
    .content { position: relative; min-height: min(566px, 78vh); display: flex; flex-direction: column; justify-content: end; padding: calc(var(--nav-h) + 80px) var(--gutter) 0; }
    h1 { font-size: 28px; }
    .audience { margin-top: 4px; font-size: 14px; }
    p { max-width: 640px; margin-top: 24px; font-size: 14px; line-height: 20px; display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; overflow: hidden; }
    .more { align-self: start; margin-top: 8px; font-size: 14px; font-weight: 500; text-transform: uppercase; }
    .buttons { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; margin-top: 24px; }
  `];
  override render() {
    const d = this.data;
    const src = thumbUrl(d.thumbnail?.musicThumbnailRenderer.thumbnail.thumbnails, 1200);
    return html`${src ? html`<div class="image"><img src=${src} alt=""></div>` : nothing}
      <div class="content">
        <h1>${renderText(d.title)}</h1>
        <div class="audience muted">${renderText(d.monthlyListenerCount)}</div>
        ${d.description ? html`<p>${renderText(d.description)}</p>
          <button type="button" class="more" @click=${() => popups.open({ kind: 'text', title: plain(d.title), body: d.description! })}>More</button>` : nothing}
        <div class="buttons">${renderNode(d.playButton)}${renderNode(d.startRadioButton)}${renderNode(d.subscriptionButton)}${renderNode(d.menu)}</div>
      </div>`;
  }
}
register('musicImmersiveHeaderRenderer', 'ytm-immersive-header', ImmersiveHeader);
