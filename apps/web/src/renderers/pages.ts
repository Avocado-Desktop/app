import { css, html } from 'lit';
import { Renderer, register, renderNode } from '../registry.ts';

const block = css`:host { display: block; }`;

class SingleColumn extends Renderer<'singleColumnBrowseResultsRenderer'> {
  static override styles = block;
  override render() { return renderNode(this.data.tabs[0]?.tabRenderer.content); }
}
register('singleColumnBrowseResultsRenderer', 'ytm-single-column-browse-results', SingleColumn);

class TabbedSearch extends Renderer<'tabbedSearchResultsRenderer'> {
  static override styles = block;
  override render() { return renderNode((this.data.tabs.find((t) => t.tabRenderer.selected) ?? this.data.tabs[0])?.tabRenderer.content); }
}
register('tabbedSearchResultsRenderer', 'ytm-tabbed-search-results', TabbedSearch);

class TwoColumn extends Renderer<'twoColumnBrowseResultsRenderer'> {
  static override styles = css`
    :host { display: grid; grid-template-columns: 261px minmax(0, 1fr); gap: 40px; align-items: start; margin-inline: calc(68px - var(--gutter)) calc(52px - var(--gutter)); }
    .side { position: sticky; top: calc(var(--nav-h) + 24px); }
    :host > div { --shelf-title: 24px; --row-h: 76px; }
    @media (max-width: 1149px) { :host { margin-inline: 0; } }
    @media (max-width: 935px) { :host { grid-template-columns: minmax(0, 1fr); gap: 32px; } .side { position: static; justify-self: center; width: min(100%, 420px); } }
  `;
  override render() {
    return html`<div class="side">${renderNode(this.data.tabs[0]?.tabRenderer.content)}</div>
      <div>${renderNode(this.data.secondaryContents)}</div>`;
  }
}
register('twoColumnBrowseResultsRenderer', 'ytm-two-column-browse-results', TwoColumn);
