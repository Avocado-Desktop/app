import { LitElement, css, html, nothing, type PropertyValues } from 'lit';
import { property, state } from 'lit/decorators.js';
import { dispatch, link } from '../endpoints.ts';
import { hasIcon, icon } from '../icons.ts';
import { player } from '../player-store.ts';
import { Renderer, register, renderNode } from '../registry.ts';
import { StoreController } from '../store-controller.ts';
import { router } from '../router.ts';
import { shared } from '../styles/shared.ts';
import { plain, renderText, thumbUrl } from '../text.ts';

class Thumbnail extends Renderer<'musicThumbnailRenderer'> {
  static override styles = [shared, css`
    :host { display: block; aspect-ratio: 1; }
    img { display: block; width: 100%; height: 100%; object-fit: cover; border-radius: var(--thumb-radius, 8px); background: var(--fill); }
    img.fit { object-fit: contain; background: none; }
    .circle { border-radius: 50%; }
  `];
  override render() {
    const { thumbnailCrop, thumbnailScale, thumbnail } = this.data;
    const src = thumbUrl(thumbnail.thumbnails, 200);
    const shape = thumbnailCrop === 'MUSIC_THUMBNAIL_CROP_CIRCLE' ? 'circle' : thumbnailScale === 'MUSIC_THUMBNAIL_SCALE_ASPECT_FIT' ? 'fit' : '';
    return src ? html`<img class=${shape} src=${src} alt="" loading="lazy" decoding="async" draggable="false">` : nothing;
  }
}
register('musicThumbnailRenderer', 'ytm-thumbnail', Thumbnail);

/** Sized and coloured by its surroundings through --play-* properties. */
class PlayButton extends Renderer<'musicPlayButtonRenderer'> {
  constructor() {
    super();
    new StoreController(this, player);
  }
  static override styles = [shared, css`
    :host { display: block; }
    button {
      display: grid; place-items: center; width: var(--play-size, 40px); height: var(--play-size, 40px); border-radius: 50%;
      background: var(--play-bg, rgb(0 0 0 / 0.6)); color: var(--play-fg, #fff); transition: transform 0.15s var(--ease);
    }
    button:hover { transform: scale(var(--play-grow, 1.1)); }
    button:focus-visible { border-radius: 50%; }
    .bars { display: flex; align-items: end; gap: 2px; height: 14px; }
    .bars i { width: 3px; height: 100%; background: currentColor; transform-origin: bottom; animation: bounce 0.9s ease-in-out infinite alternate; }
    .bars i:nth-child(2) { animation-duration: 0.6s; }
    .bars i:nth-child(3) { animation-duration: 0.75s; }
    @keyframes bounce { from { transform: scaleY(0.25); } }
    button:hover .bars, button:focus-visible .bars { display: none; }
    .pause { display: none; }
    button:hover .pause, button:focus-visible .pause, .plain .pause { display: block; }
  `];
  override render() {
    // A signed-in playlist header leaves it out: the button then plays the playlist being shown
    const list = new URLSearchParams(router.page.split('?')[1]).get('list');
    const endpoint = this.data.playNavigationEndpoint ?? (list ? { watchPlaylistEndpoint: { playlistId: list } } : undefined);
    const current = player.matches(endpoint);
    const pausing = current && player.playing;
    const label = (pausing ? this.data.accessibilityPauseData : this.data.accessibilityPlayData)?.accessibilityData.label;
    // Lets the surrounding overlay stay visible while this is what's playing
    const root = this.getRootNode();
    if (root instanceof ShadowRoot && root.host.localName === 'ytm-thumbnail-overlay') root.host.toggleAttribute('active', current);
    const inOverlay = root instanceof ShadowRoot && root.host.localName === 'ytm-thumbnail-overlay';
    return html`<button type="button" class=${inOverlay ? '' : 'plain'} aria-label=${label || (pausing ? 'Pause' : 'Play')}
      @click=${(e: Event) => { e.stopPropagation(); current ? player.toggle() : dispatch(endpoint); }}>
      ${pausing ? html`${inOverlay ? html`<span class="bars"><i></i><i></i><i></i></span>` : nothing}<span class="pause">${icon('PAUSE')}</span>` : icon('PLAY_ARROW')}</button>`;
  }
}
register('musicPlayButtonRenderer', 'ytm-play-button', PlayButton);

class InlineBadge extends Renderer<'musicInlineBadgeRenderer'> {
  static override styles = css`:host { display: inline-flex; flex: none; vertical-align: -2px; }`;
  override render() {
    const { icon: glyph, accessibilityData } = this.data;
    return hasIcon(glyph.iconType)
      ? html`<span role="img" style="display:flex" aria-label=${accessibilityData?.accessibilityData.label ?? ''}>${icon(glyph.iconType, glyph.iconType === 'KEEP' ? 12 : 16)}</span>` : nothing;
  }
}
register('musicInlineBadgeRenderer', 'ytm-inline-badge', InlineBadge);

const argb = (n: number) => `rgb(${(n >>> 16) & 255} ${(n >>> 8) & 255} ${n & 255} / ${(n >>> 24) / 255})`;

class TextBadge extends Renderer<'textBadgeRenderer'> {
  static override styles = css`span { display: inline-block; padding: 1px 4px; border-radius: 2px; font-size: 10px; font-weight: 500; line-height: 14px; vertical-align: 1px; }`;
  override render() {
    const { label, backgroundColor = 0x1affffff, textColor = 0xffffffff } = this.data;
    return html`<span style="background:${argb(backgroundColor)};color:${argb(textColor)}">${plain(label)}</span>`;
  }
}
register('textBadgeRenderer', 'ytm-text-badge', TextBadge);

const BUTTON_STYLES: Record<string, string> = {
  STYLE_DARK_ON_WHITE: 'solid', STYLE_PRIMARY: 'solid', STYLE_TEXT: 'outline', STYLE_BLUE_TEXT: 'outline', STYLE_MONO_ICON: 'round',
};
class Button extends Renderer<'buttonRenderer'> {
  static override styles = [shared, css`
    :host { display: inline-block; }
    .pill { flex: 1; }
    .round { display: grid; place-items: center; width: 40px; height: 40px; border-radius: 50%; background: var(--fill); }
    .round:hover { background: var(--fill-strong); }
  `];
  override render() {
    const { text, icon: glyph, style, navigationEndpoint, command, isDisabled } = this.data;
    const endpoint = navigationEndpoint ?? command;
    if (!endpoint || isDisabled) return nothing;
    const kind = BUTTON_STYLES[style ?? ''] ?? '';
    const picture = hasIcon(glyph?.iconType) ? icon(glyph.iconType, 22) : nothing;
    return kind === 'round' ? link(endpoint, picture, kind, plain(text)) : link(endpoint, html`${picture}${plain(text)}`, `pill ${kind}`);
  }
}
register('buttonRenderer', 'ytm-button', Button);

class ToggleButton extends Renderer<'toggleButtonRenderer'> {
  @state() private on = false;
  static override styles = [shared, css`
    :host { display: inline-block; }
    .icon-button { background: var(--fill); }
    .icon-button:hover { background: var(--fill-strong); }
  `];
  override willUpdate(changed: PropertyValues<this>) { if (changed.has('data')) this.on = !!this.data.isToggled; }
  private toggle() {
    const { defaultNavigationEndpoint, defaultServiceEndpoint, toggledServiceEndpoint } = this.data;
    dispatch(this.on ? toggledServiceEndpoint : defaultServiceEndpoint ?? defaultNavigationEndpoint);
    if (defaultServiceEndpoint) this.on = !this.on;
  }
  override render() {
    const d = this.data;
    const glyph = (this.on ? d.toggledIcon : d.defaultIcon)?.iconType;
    const label = plain(this.on ? d.toggledText : d.defaultText);
    if (!hasIcon(glyph) && !label) return nothing;
    return html`<button type="button" class=${label ? 'pill' : 'icon-button'} aria-pressed=${this.on ? 'true' : 'false'}
      aria-label=${label || 'Save to library'} @click=${this.toggle}>${hasIcon(glyph) ? icon(glyph, 20) : nothing}${label}</button>`;
  }
}
register('toggleButtonRenderer', 'ytm-toggle-button', ToggleButton);

class SubscribeButton extends Renderer<'subscribeButtonRenderer'> {
  static override styles = [shared, css`
    button { border: 1px solid var(--accent); color: var(--accent); background: none; }
    button:hover { background: color-mix(in srgb, var(--accent) 15%, transparent); }
    button[aria-pressed='true'] { border-color: var(--fill-strong); color: var(--muted); }
  `];
  override render() {
    const { subscribed, subscribedButtonText, unsubscribedButtonText, subscriberCountText, serviceEndpoints, signInEndpoint } = this.data;
    const endpoint = signInEndpoint ?? serviceEndpoints?.find((e) => (subscribed ? e.unsubscribeEndpoint : e.subscribeEndpoint));
    return html`<button type="button" class="pill" aria-pressed=${subscribed ? 'true' : 'false'} @click=${() => dispatch(endpoint)}>
      ${plain(subscribed ? subscribedButtonText : unsubscribedButtonText)} ${plain(subscriberCountText)}</button>`;
  }
}
register('subscribeButtonRenderer', 'ytm-subscribe-button', SubscribeButton);

class Message extends Renderer<'messageRenderer'> {
  static override styles = [shared, css`:host { display: block; padding: 8px 0; } p { max-width: 60ch; line-height: 1.5; overflow-wrap: anywhere; }`];
  override render() {
    const { text, subtext, button } = this.data;
    return html`${text ? html`<p>${renderText(text)}</p>` : nothing}${renderNode(subtext)}${button ? html`<ytm-button .data=${button.buttonRenderer}></ytm-button>` : nothing}`;
  }
}
register('messageRenderer', 'ytm-message', Message);

class MessageSubtext extends Renderer<'messageSubtextRenderer'> {
  static override styles = [shared, css`:host { display: block; margin: 8px 0 16px; }`];
  override render() { return html`<p class="muted">${renderText(this.data.text)}</p>`; }
}
register('messageSubtextRenderer', 'ytm-message-subtext', MessageSubtext);

/** Stands in for any renderer the registry has no element for. */
class Unknown extends LitElement {
  @property({ attribute: false }) key = '';
  static override styles = css`
    :host { display: block; padding: 12px 14px; border: 1px dashed var(--fill-strong); border-radius: 8px; color: var(--muted); font-size: 13px; }
    code { color: var(--accent); overflow-wrap: anywhere; }
  `;
  override render() { return html`No element registered for <code>${this.key}</code>`; }
}
customElements.define('ytm-unknown', Unknown);
