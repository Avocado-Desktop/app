/**
 * The heart of the experiment: the server names a renderer, this decides which element draws it.
 * Nothing else in the frontend knows what a given page contains.
 */
import { LitElement, nothing, type TemplateResult } from 'lit';
import { property } from 'lit/decorators.js';
import { html, unsafeStatic } from 'lit/static-html.js';
import type { RendererKey, RendererMap, RendererNode } from '@sdui/innertube-types';

const tags = new Map<string, string>();

/** Known, but there is no UI for them on purpose. The continuation stands for the songs past a long playlist's first hundred. */
const IGNORED = new Set(['musicShelfDividerRenderer', 'continuationItemRenderer']);

/** Base for every renderer element: `data` is the object found under the renderer's key. */
export abstract class Renderer<K extends RendererKey> extends LitElement {
  @property({ attribute: false }) data!: RendererMap[K];
}

export function register<K extends RendererKey>(key: K, tag: `ytm-${string}`, element: new () => Renderer<K>): void {
  customElements.define(tag, element);
  tags.set(key, tag);
}

/** `{ musicShelfRenderer: data }` → `<ytm-shelf .data=${data}>` */
export function renderNode(node: RendererNode | undefined): TemplateResult | typeof nothing {
  const [key, data] = Object.entries(node ?? {})[0] ?? [];
  if (!key || IGNORED.has(key)) return nothing;
  const tag = tags.get(key);
  // An unmapped key is drawn as a labelled box, so gaps are visible rather than silent.
  if (!tag) return html`<ytm-unknown .key=${key}></ytm-unknown>`;
  const name = unsafeStatic(tag);
  return html`<${name} .data=${data}></${name}>`;
}

export const renderList = (nodes: RendererNode[] | undefined) => (nodes ?? []).map(renderNode);
