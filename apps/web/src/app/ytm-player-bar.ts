import { LitElement, css, html, nothing } from 'lit';
import { state } from 'lit/decorators.js';
import { icon } from '../icons.ts';
import { player } from '../player-store.ts';
import { StoreController } from '../store-controller.ts';
import { shared } from '../styles/shared.ts';
import { plain, renderText, thumbUrl } from '../text.ts';
import './ytm-queue.ts';

const clock = (s: number) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, '0')}`;

class PlayerBar extends LitElement {
  @state() private queueOpen = false;
  constructor() {
    super();
    new StoreController(this, player);
  }
  static override styles = [shared, css`
    .bar { position: fixed; z-index: 4; inset: auto 0 0; height: var(--player-h); display: grid; grid-template-columns: minmax(0, 1fr) auto minmax(0, 1fr); align-items: center; gap: 24px; padding: 0 20px; background: var(--surface); }
    .seek { position: absolute; inset: -8px 0 auto; width: 100%; height: 16px; margin: 0; appearance: none; background: none; cursor: pointer; }
    .seek::-moz-range-track { height: 3px; background: var(--line); }
    .seek::-moz-range-progress { height: 3px; background: var(--accent); }
    .seek::-moz-range-thumb { width: 12px; height: 12px; border: 0; border-radius: 50%; background: var(--accent); }
    .seek::-webkit-slider-runnable-track { height: 3px; background: linear-gradient(to right, var(--accent) var(--done), var(--line) var(--done)); }
    .seek::-webkit-slider-thumb { appearance: none; width: 12px; height: 12px; margin-top: -4.5px; border-radius: 50%; background: var(--accent); }
    .track { display: flex; align-items: center; gap: 14px; min-width: 0; }
    .track img { width: 48px; height: 48px; object-fit: cover; border-radius: 4px; }
    .track div { min-width: 0; }
    .title { font-weight: 600; }
    .small { font-size: 14px; }
    .controls { display: flex; align-items: center; gap: 6px; }
    .main { background: var(--text); color: var(--bg); width: 46px; height: 46px; }
    .main:hover:not(:disabled) { background: #fff; }
    .side { display: flex; justify-content: end; align-items: center; gap: 12px; font-variant-numeric: tabular-nums; }
    .on { color: var(--accent); }
    @media (max-width: 820px) { .bar { grid-template-columns: minmax(0, 1fr) auto auto; gap: 8px; padding: 0 12px; } .time { display: none; } }
  `];
  override render() {
    const { current, position, duration, playing, index, queue } = player;
    return html`
      ${this.queueOpen && current ? html`<ytm-queue @close=${() => { this.queueOpen = false; }}></ytm-queue>` : nothing}
      <section class="bar" aria-label="Player">
        ${current ? html`<input class="seek" type="range" min="0" max=${duration} step="1" .value=${String(Math.floor(position))} aria-label="Seek"
          aria-valuetext="${clock(position)} of ${clock(duration)}" style="--done:${duration ? (position / duration) * 100 : 0}%"
          @input=${(e: Event) => player.seek(Number((e.target as HTMLInputElement).value))}>` : nothing}
        <div class="track">${current ? html`
          <img src=${thumbUrl(current.thumbnail.thumbnails, 100) ?? ''} alt="">
          <div><div class="title clip">${plain(current.title)}</div><div class="small muted clip">${renderText(current.longBylineText)}</div></div>`
          : html`<div class="muted clip">${player.loading ? 'Loading queue…' : 'Nothing playing'}</div>`}</div>
        <div class="controls">
          <button type="button" class="icon-button" aria-label="Previous" ?disabled=${!current} @click=${() => player.previous()}>${icon('SKIP_PREVIOUS')}</button>
          <button type="button" class="icon-button main" aria-label=${playing ? 'Pause' : 'Play'} ?disabled=${!current} @click=${() => player.toggle()}>${icon(playing ? 'PAUSE' : 'PLAY_ARROW', 26)}</button>
          <button type="button" class="icon-button" aria-label="Next" ?disabled=${!current || index >= queue.length - 1} @click=${() => player.next()}>${icon('SKIP_NEXT')}</button>
        </div>
        <div class="side">
          ${current ? html`<span class="time small muted">${clock(position)} / ${clock(duration)}</span>` : nothing}
          <button type="button" class="icon-button ${this.queueOpen ? 'on' : ''}" aria-label="Queue" aria-expanded=${this.queueOpen ? 'true' : 'false'} ?disabled=${!current}
            @click=${() => { this.queueOpen = !this.queueOpen; }}>${icon('QUEUE')}</button>
        </div>
      </section>`;
  }
}
customElements.define('ytm-player-bar', PlayerBar);
