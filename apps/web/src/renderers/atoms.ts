import { LitElement, css, html, nothing } from 'lit';
import { property } from 'lit/decorators.js';
import { dispatch, link } from '../endpoints.ts';
import { hasIcon, icon } from '../icons.ts';
import { player } from '../player-store.ts';
import { Renderer, register } from '../registry.ts';
import { StoreController } from '../store-controller.ts';
import { shared } from '../styles/shared.ts';
import { plain, renderText, thumbUrl } from '../text.ts';

class Thumbnail extends Renderer<'musicThumbnailRenderer'> {
  static override styles = [shared, css`
    :host { display: block; aspect-ratio: 1; }
    img { display: block; width: 100%; height: 100%; object-fit: cover; border-radius: var(--radius); background: var(--surface); }
    .circle { border-radius: 50%; }
  `];
  override render() {
    const circle = this.data.thumbnailCrop === 'MUSIC_THUMBNAIL_CROP_CIRCLE';
    const src = thumbUrl(this.data.thumbnail.thumbnails, 200);
    return src ? html`<img class=${circle ? 'circle' : ''} src=${src} alt="" loading="lazy" decoding="async">` : nothing;
  }
}
register('musicThumbnailRenderer', 'ytm-thumbnail', Thumbnail);

class PlayButton extends Renderer<'musicPlayButtonRenderer'> {
  constructor() {
    super();
    new StoreController(this, player);
  }
  static override styles = [shared, css`
    :host { display: block; }
    button {
      display: grid; place-items: center; width: var(--play-size, 44px); height: var(--play-size, 44px); border-radius: 50%;
      background: var(--accent); color: var(--on-accent); transition: transform 0.15s;
    }
    button:hover { transform: scale(1.06); }
    button:focus-visible { border-radius: 50%; }
  `];
  override render() {
    const endpoint = this.data.playNavigationEndpoint;
    const current = player.matches(endpoint);
    const pausing = current && player.playing;
    const label = (pausing ? this.data.accessibilityPauseData : this.data.accessibilityPlayData)?.accessibilityData.label;
    // Lets the surrounding overlay stay visible while this is what's playing
    this.toggleAttribute('active', current);
    const root = this.getRootNode();
    if (root instanceof ShadowRoot) root.host.toggleAttribute('active', current);
    return html`<button type="button" aria-label=${label || (pausing ? 'Pause' : 'Play')}
      @click=${(e: Event) => { e.stopPropagation(); current ? player.toggle() : dispatch(endpoint); }}>
      ${icon((pausing ? this.data.pauseIcon : this.data.playIcon)?.iconType ?? 'PLAY_ARROW')}</button>`;
  }
}
register('musicPlayButtonRenderer', 'ytm-play-button', PlayButton);

class Button extends Renderer<'buttonRenderer'> {
  static override styles = [shared, css`:host { display: inline-block; }`];
  override render() {
    const { text, icon: glyph, style, navigationEndpoint, command, isDisabled } = this.data;
    const endpoint = navigationEndpoint ?? command;
    if (!endpoint || isDisabled) return nothing;
    const solid = style === 'STYLE_DARK_ON_WHITE' || style === 'STYLE_PRIMARY';
    return link(endpoint, html`${hasIcon(glyph?.iconType) ? icon(glyph.iconType, 20) : nothing}${plain(text)}`, solid ? 'pill solid' : 'pill');
  }
}
register('buttonRenderer', 'ytm-button', Button);

class ToggleButton extends Renderer<'toggleButtonRenderer'> {
  static override styles = [shared, css`:host { display: inline-block; }`];
  override render() {
    const d = this.data;
    const glyph = (d.isToggled ? d.toggledIcon : d.defaultIcon)?.iconType;
    const label = plain(d.isToggled ? d.toggledText : d.defaultText);
    if (!hasIcon(glyph) && !label) return nothing;
    return html`<button type="button" class=${label ? 'pill' : 'icon-button'} aria-label=${label || 'Save to library'}
      @click=${() => dispatch(d.defaultNavigationEndpoint)}>${hasIcon(glyph) ? icon(glyph) : nothing}${label}</button>`;
  }
}
register('toggleButtonRenderer', 'ytm-toggle-button', ToggleButton);

class Message extends Renderer<'messageRenderer'> {
  static override styles = [shared, css`:host { display: block; padding: 8px 0; } p { max-width: 60ch; overflow-wrap: anywhere; }`];
  override render() {
    const { text, button } = this.data;
    return html`${text ? html`<p>${renderText(text)}</p>` : nothing}${button ? html`<ytm-button .data=${button.buttonRenderer}></ytm-button>` : nothing}`;
  }
}
register('messageRenderer', 'ytm-message', Message);

/** Stands in for any renderer the registry has no element for. */
class Unknown extends LitElement {
  @property({ attribute: false }) key = '';
  static override styles = css`
    :host { display: block; padding: 12px 14px; border: 1px dashed var(--line); border-radius: var(--radius); color: var(--muted); font-size: 13px; }
    code { color: var(--accent); overflow-wrap: anywhere; }
  `;
  override render() { return html`No element registered for <code>${this.key}</code>`; }
}
customElements.define('ytm-unknown', Unknown);
