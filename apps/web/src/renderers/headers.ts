import { css, html, nothing } from 'lit';
import { state } from 'lit/decorators.js';
import { Renderer, register, renderList, renderNode } from '../registry.ts';
import { shared } from '../styles/shared.ts';
import { plain, renderText, thumbUrl } from '../text.ts';

const LONG = 200;

class DescriptionShelf extends Renderer<'musicDescriptionShelfRenderer'> {
  @state() private open = false;
  static override styles = [shared, css`
    :host { display: block; }
    h2 { font-size: 24px; margin-bottom: 4px; }
    .body { max-width: 68ch; white-space: pre-line; margin-top: 8px; }
    .body.closed { display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 3; overflow: hidden; }
    button { font-weight: 600; margin-top: 6px; }
  `];
  override render() {
    const { header, subheader, description } = this.data;
    const long = plain(description).length > LONG;
    return html`
      ${header ? html`<h2>${renderText(header)}</h2>` : nothing}
      ${subheader ? html`<div class="muted">${renderText(subheader)}</div>` : nothing}
      <div class="body ${long && !this.open ? 'closed' : ''}">${renderText(description)}</div>
      ${long ? html`<button type="button" class="link" aria-expanded=${this.open ? 'true' : 'false'} @click=${() => { this.open = !this.open; }}>${this.open ? 'Less' : 'More'}</button>` : nothing}`;
  }
}
register('musicDescriptionShelfRenderer', 'ytm-description-shelf', DescriptionShelf);

/** Playlist and album header: the left column of the two-column page. */
class ResponsiveHeader extends Renderer<'musicResponsiveHeaderRenderer'> {
  static override styles = [shared, css`
    :host { display: flex; flex-direction: column; gap: 16px; }
    ytm-thumbnail { width: min(100%, 300px); }
    h1 { font-size: 32px; overflow-wrap: anywhere; }
    .meta { display: grid; gap: 4px; }
    .buttons { display: flex; flex-wrap: wrap; align-items: center; gap: 10px; --play-size: 52px; }
  `];
  override render() {
    const d = this.data;
    const by = d.straplineTextOne ? renderText(d.straplineTextOne) : d.facepile?.avatarStackViewModel.text?.content;
    return html`
      ${renderNode(d.thumbnail)}
      <div class="meta">
        <h1>${renderText(d.title)}</h1>
        ${by ? html`<div>${by}</div>` : nothing}
        <div class="muted">${renderText(d.subtitle)}</div>
        <div class="muted">${renderText(d.secondSubtitle)}</div>
      </div>
      <div class="buttons">${renderList(d.buttons)}</div>
      ${renderNode(d.description)}`;
  }
}
register('musicResponsiveHeaderRenderer', 'ytm-responsive-header', ResponsiveHeader);

class ImmersiveHeader extends Renderer<'musicImmersiveHeaderRenderer'> {
  static override styles = [shared, css`
    :host { display: block; position: relative; margin: calc(-1 * var(--page-top)) calc(-1 * var(--gutter)) 40px; }
    img { position: absolute; inset: 0; width: 100%; height: 100%; object-fit: cover; }
    .veil { position: absolute; inset: 0; background: linear-gradient(to top, var(--bg), rgb(23 19 28 / 0.72) 55%, rgb(23 19 28 / 0.35)); }
    .content { position: relative; min-height: clamp(320px, 46vh, 480px); display: flex; flex-direction: column; justify-content: end; gap: 12px; padding: 48px var(--gutter) 0; }
    h1 { font-size: clamp(40px, 6vw, 72px); letter-spacing: -0.02em; }
    p { max-width: 62ch; display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 3; overflow: hidden; }
    .buttons { display: flex; flex-wrap: wrap; gap: 10px; margin-top: 6px; }
  `];
  override render() {
    const d = this.data;
    const src = thumbUrl(d.thumbnail?.musicThumbnailRenderer.thumbnail.thumbnails, 1200);
    return html`${src ? html`<img src=${src} alt="">` : nothing}<div class="veil"></div>
      <div class="content">
        <h1>${renderText(d.title)}</h1>
        ${d.description ? html`<p>${renderText(d.description)}</p>` : nothing}
        <div>${renderText(d.monthlyListenerCount)}</div>
        <div class="buttons">${renderNode(d.playButton)}${renderNode(d.startRadioButton)}</div>
      </div>`;
  }
}
register('musicImmersiveHeaderRenderer', 'ytm-immersive-header', ImmersiveHeader);
