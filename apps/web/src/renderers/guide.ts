import { css, html, nothing } from 'lit';
import { link } from '../endpoints.ts';
import { hasIcon, icon } from '../icons.ts';
import { Renderer, register, renderList, renderNode } from '../registry.ts';
import { hrefFor, router } from '../router.ts';
import { StoreController } from '../store-controller.ts';
import { shared } from '../styles/shared.ts';
import { plain, renderText } from '../text.ts';

// The guide has three forms (full, mini rail, bottom bar), chosen by --guide-* properties and `compact` on the app.
class GuideSection extends Renderer<'guideSectionRenderer'> {
  static override styles = css`:host { display: var(--guide-section, block); }`;
  override render() { return renderList(this.data.items); }
}
register('guideSectionRenderer', 'ytm-guide-section', GuideSection);

class GuideEntry extends Renderer<'guideEntryRenderer'> {
  constructor() {
    super();
    new StoreController(this, router);
  }
  static override styles = [shared, css`
    :host { display: block; min-width: 0; flex: 1; }
    :host(:not([primary])) { display: var(--guide-secondary, block); }
    .entry {
      display: flex; flex-direction: var(--guide-dir, row); align-items: center; justify-content: var(--guide-justify, start); gap: var(--guide-gap, 20px); width: 100%;
      height: var(--guide-h, 48px); padding: 0 var(--guide-pad, 16px); border-radius: 8px; font-size: var(--guide-font, 16px);
    }
    .entry:hover { background: var(--fill); }
    :host([current]) .entry { background: var(--guide-current, var(--fill)); font-weight: 500; }
    :host(:not([primary])) .entry { font-size: 14px; }
    .entry.pill-button { justify-content: center; gap: 8px; height: 36px; margin: 0 8px 12px; width: calc(100% - 16px); border-radius: 18px; background: var(--fill); font-weight: 500; }
    .clip { max-width: 100%; }
  `];
  override render() {
    const { navigationEndpoint, icon: glyph, formattedTitle, isPrimary } = this.data;
    const target = hrefFor(navigationEndpoint);
    // Chips on the home page only change the query, so compare home by path
    const current = target === '/' ? /^\/(\?|$)/.test(router.page) : target === router.page;
    this.toggleAttribute('current', current);
    this.toggleAttribute('primary', !!isPrimary);
    const picture = current && hasIcon(`${glyph.iconType}_ON`) ? `${glyph.iconType}_ON` : glyph.iconType;
    return link(navigationEndpoint, html`${hasIcon(picture) ? icon(picture) : nothing}<span class="clip">${plain(formattedTitle)}</span>`, target ? 'entry' : 'entry pill-button');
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
