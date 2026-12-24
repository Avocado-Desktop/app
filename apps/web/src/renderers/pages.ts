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
    :host { display: grid; grid-template-columns: 300px minmax(0, 1fr); gap: 48px; align-items: start; }
    .side { position: sticky; top: calc(var(--nav-h) + 24px); }
    @media (max-width: 1080px) { :host { grid-template-columns: 1fr; gap: 24px; } .side { position: static; } }
  `;
  override render() {
    return html`<div class="side">${renderNode(this.data.tabs[0]?.tabRenderer.content)}</div>
      <div>${renderNode(this.data.secondaryContents)}</div>`;
  }
}
register('twoColumnBrowseResultsRenderer', 'ytm-two-column-browse-results', TwoColumn);
