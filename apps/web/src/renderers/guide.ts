import { css, html } from 'lit';
import { hrefFor, router } from '../router.ts';
import { link } from '../endpoints.ts';
import { icon } from '../icons.ts';
import { Renderer, register, renderList, renderNode } from '../registry.ts';
import { StoreController } from '../store-controller.ts';
import { shared } from '../styles/shared.ts';
import { plain, renderText } from '../text.ts';

class GuideSection extends Renderer<'guideSectionRenderer'> {
  static override styles = css`
    :host { display: block; }
    @media (max-width: 820px) { :host { display: flex; flex: none; } }
  `;
  override render() { return renderList(this.data.items); }
}
register('guideSectionRenderer', 'ytm-guide-section', GuideSection);

class GuideEntry extends Renderer<'guideEntryRenderer'> {
  constructor() {
    super();
    new StoreController(this, router);
  }
  static override styles = [shared, css`
    :host { display: block; min-width: 0; }
    .entry { display: flex; align-items: center; gap: 14px; height: 44px; padding: 0 12px; border-radius: var(--radius); color: var(--muted); font-weight: 600; }
    .entry:hover { color: var(--text); background: var(--surface); text-decoration: none; }
    :host([current]) .entry { color: var(--text); background: var(--raised); }
    @media (max-width: 820px) { .entry { gap: 8px; height: 40px; } }
  `];
  override render() {
    const { navigationEndpoint, icon: glyph, formattedTitle } = this.data;
    const target = hrefFor(navigationEndpoint);
    // Chips on the home page only change the query, so compare home by path
    this.toggleAttribute('current', target === '/' ? location.pathname === '/' : target === router.href);
    return link(navigationEndpoint, html`${icon(glyph.iconType)}<span class="clip">${plain(formattedTitle)}</span>`, 'entry');
  }
}
register('guideEntryRenderer', 'ytm-guide-entry', GuideEntry);

class SigninPromo extends Renderer<'guideSigninPromoRenderer'> {
  static override styles = [shared, css`
    :host { display: grid; gap: 14px; padding: 0 12px; font-size: 14px; }
    @media (max-width: 820px) { :host { display: none; } }
  `];
  override render() {
    return html`<p class="muted">${renderText(this.data.descriptiveText)}</p><div>${renderNode(this.data.signInButton)}</div>`;
  }
}
register('guideSigninPromoRenderer', 'ytm-guide-signin-promo', SigninPromo);
