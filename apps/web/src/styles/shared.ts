import { css } from 'lit';

/** Adopted by every element, since page styles don't cross shadow roots. */
export const shared = css`
  *, ::before, ::after { box-sizing: border-box; }
  :host([hidden]) { display: none; }
  h1, h2, h3, p, ul { margin: 0; padding: 0; }
  h1, h2, h3 { font-weight: 700; line-height: 1.15; text-wrap: balance; }
  button, input { font: inherit; color: inherit; }
  button { background: none; border: 0; padding: 0; cursor: pointer; text-align: inherit; }
  a { color: inherit; text-decoration: none; }
  .link:hover { text-decoration: underline; text-underline-offset: 3px; }
  .muted { color: var(--muted); }
  .clip { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  /* Buttons are atomic boxes, so a long one needs its own ellipsis */
  .clip > button { max-width: 100%; overflow: hidden; text-overflow: ellipsis; vertical-align: bottom; }
  :focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; border-radius: 3px; }
  .pill {
    display: inline-flex; align-items: center; gap: 8px; min-height: 40px; padding: 0 18px;
    border-radius: 20px; border: 1px solid var(--line); font-weight: 600; white-space: nowrap;
  }
  .pill:hover { background: var(--raised); text-decoration: none; }
  .pill.solid { background: var(--accent); color: var(--on-accent); border-color: transparent; }
  .pill.solid:hover { background: #ffc79e; }
  .pill:focus-visible { border-radius: 20px; }
  .icon-button { display: inline-grid; place-items: center; width: 40px; height: 40px; border-radius: 50%; flex: none; }
  .icon-button:hover:not(:disabled) { background: var(--raised); }
  .icon-button:disabled { opacity: 0.35; cursor: default; }
  .icon-button:focus-visible { border-radius: 50%; }
  @media (prefers-reduced-motion: reduce) { *, ::before, ::after { transition: none !important; animation: none !important; scroll-behavior: auto !important; } }
`;
