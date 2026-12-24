import { css, html, nothing } from 'lit';
import { dispatch, link } from '../endpoints.ts';
import { hasIcon, icon } from '../icons.ts';
import { player } from '../player-store.ts';
import { Renderer, register, renderList, renderNode } from '../registry.ts';
import { hrefFor, router } from '../router.ts';
import { StoreController } from '../store-controller.ts';
import { shared } from '../styles/shared.ts';
import { plain, renderText } from '../text.ts';

// The guide has three forms (full, mini rail, bottom bar), chosen by --guide-* properties and `compact` on the app.
class GuideSection extends Renderer<'guideSectionRenderer'> {
  static override styles = css`
    :host { display: var(--guide-section, block); }
    /* The playlists scroll on their own, below the button */
    :host([playlists]) { display: var(--guide-secondary, flex); flex-direction: column; flex: 0 1 auto; min-height: 0; }
    .buttons ytm-button { display: flex; }
    .items { overflow-y: auto; overscroll-behavior: contain; scrollbar-width: none; }
    .buttons { flex: none; padding: 0 12px; margin-bottom: 16px; }
  `;
  override render() {
    const { items, header } = this.data;
    const playlists = !items[0]?.guideEntryRenderer?.isPrimary && !!items[0]?.guideEntryRenderer;
    this.toggleAttribute('playlists', playlists);
    if (!playlists) return renderList(items);
    return html`${header ? html`<div class="buttons">${renderList(header.guideSectionButtonListHeaderRenderer.buttons)}</div>` : nothing}
      <div class="items">${renderList(items)}</div>`;
  }
}
register('guideSectionRenderer', 'ytm-guide-section', GuideSection);

class GuideEntry extends Renderer<'guideEntryRenderer'> {
  constructor() {
    super();
    new StoreController(this, router);
    new StoreController(this, player);
  }
  static override styles = [shared, css`
    :host { display: block; position: relative; min-width: 0; flex: 1; }
    .entry {
      display: flex; flex-direction: var(--guide-dir, row); align-items: center; justify-content: var(--guide-justify, start); gap: var(--guide-gap, 20px); width: 100%;
      height: var(--guide-h, 48px); padding: 0 var(--guide-pad, 16px); border-radius: 8px; font-size: var(--guide-font, 16px);
    }
    .entry:hover { background: var(--fill); }
    :host([current]) .entry { background: var(--guide-current, var(--fill)); font-weight: 500; }
    :host(:not([primary])) .entry { display: grid; align-content: center; gap: 3px; height: 56px; padding: 0 16px; font-size: 14px; line-height: 18px; font-weight: 500; }
    :host(:not([primary]):is(:hover, :focus-within, [playing])) .entry { padding-right: 50px; }
    .subtitle { display: flex; align-items: center; gap: 4px; min-width: 0; font-size: 12px; line-height: 16px; font-weight: 400; color: var(--muted); }
    .play { position: absolute; top: 16px; right: 16px; display: grid; place-items: center; width: 24px; height: 24px; border-radius: 50%; background: #fff; color: var(--bg); opacity: 0; }
    :host(:is(:hover, :focus-within, [playing])) .play { opacity: 1; }
    :host([playing]) .play { background: none; color: #fff; }
    .play:focus-visible { border-radius: 50%; }
    .play .pause, :host([playing]) .play:is(:hover, :focus-visible) .sound { display: none !important; }
    .play:is(:hover, :focus-visible) .pause { display: block !important; }
    @media (hover: none) { :host(:not([primary])) .entry { padding-right: 50px; } .play { opacity: 1; } }
    .clip { max-width: 100%; }
  `];
  override render() {
    const { navigationEndpoint, icon: glyph, formattedTitle, formattedSubtitle, subtitleBadges, mouseOverButton, isPrimary } = this.data;
    const target = hrefFor(navigationEndpoint);
    // Chips on the home page only change the query, so compare home by path
    const current = target === '/' ? /^\/(\?|$)/.test(router.page) : target === router.page;
    this.toggleAttribute('current', current);
    this.toggleAttribute('primary', !!isPrimary);
    if (isPrimary) {
      const picture = current && hasIcon(`${glyph?.iconType}_ON`) ? `${glyph?.iconType}_ON` : glyph?.iconType;
      return link(navigationEndpoint, html`${hasIcon(picture) ? icon(picture) : nothing}<span class="clip">${plain(formattedTitle)}</span>`, 'entry');
    }
    const play = mouseOverButton?.musicPlayButtonRenderer;
    const loaded = player.matches(play?.playNavigationEndpoint);
    const playing = loaded && player.playing;
    this.toggleAttribute('playing', playing);
    return html`${link(navigationEndpoint, html`<span class="clip">${plain(formattedTitle)}</span>
        ${formattedSubtitle ? html`<span class="subtitle">${renderList(subtitleBadges)}<span class="clip">${plain(formattedSubtitle)}</span></span>` : nothing}`, 'entry')}
      ${play ? html`<button type="button" class="play" aria-label="${playing ? 'Pause' : 'Play'} ${plain(formattedTitle)}"
        @click=${() => (loaded ? player.toggle() : dispatch(play.playNavigationEndpoint))}>${playing
          ? html`<span class="sound">${icon('VOLUME_UP', 16)}</span><span class="pause">${icon('PAUSE', 16)}</span>` : icon('PLAY_ARROW', 16)}</button>` : nothing}`;
  }
}
register('guideEntryRenderer', 'ytm-guide-entry', GuideEntry);

class SigninPromo extends Renderer<'guideSigninPromoRenderer'> {
  static override styles = [shared, css`
    :host { display: var(--guide-secondary, block); padding: 0 16px; font-size: 12px; }
    p { margin-top: 10px; line-height: 1.5; }
  `];
  override render() {
    return html`${renderNode(this.data.signInButton)}<p class="muted">${renderText(this.data.descriptiveText)}</p>`;
  }
}
register('guideSigninPromoRenderer', 'ytm-guide-signin-promo', SigninPromo);
