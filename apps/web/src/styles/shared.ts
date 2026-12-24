import { css } from 'lit';

/** Adopted by every element, since page styles don't cross shadow roots. */
export const shared = css`
  *, ::before, ::after { box-sizing: border-box; }
  :host([hidden]), [hidden] { display: none !important; }
  h1, h2, h3, p, ul { margin: 0; padding: 0; }
  h1, h2, h3 { font-family: var(--display); font-weight: 700; line-height: 1.2; text-wrap: balance; }
  button, input, textarea { font: inherit; color: inherit; }
  button { background: none; border: 0; padding: 0; cursor: pointer; text-align: inherit; }
  a { color: inherit; text-decoration: none; }
  .link:hover { text-decoration: underline; }
  .muted { color: var(--muted); }
  .clip { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  /* Buttons are atomic boxes, so a long one needs its own ellipsis */
  .clip > button { max-width: 100%; overflow: hidden; text-overflow: ellipsis; vertical-align: bottom; }
  :focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; border-radius: 4px; }
  .pill {
    display: inline-flex; align-items: center; justify-content: center; gap: 8px; height: 36px; padding: 0 16px;
    border-radius: 18px; font-size: 14px; font-weight: 500; white-space: nowrap; background: var(--fill);
  }
  .pill:hover { background: var(--fill-strong); }
  .pill.solid { background: #f1f1f1; color: #0f0f0f; }
  .pill.solid:hover { background: #d9d9d9; }
  .pill.outline { background: none; border: 1px solid var(--fill-strong); }
  .pill.outline:hover { background: var(--fill); }
  .pill.text { background: none; }
  .pill.text:hover { background: var(--fill); }
  .pill:disabled { opacity: 0.5; cursor: default; }
  .pill:focus-visible { border-radius: 18px; }
  .icon-button { display: inline-grid; place-items: center; width: 40px; height: 40px; border-radius: 50%; flex: none; }
  .icon-button:hover:not(:disabled) { background: var(--fill); }
  .icon-button:disabled { opacity: 0.3; cursor: default; }
  .icon-button:focus-visible { border-radius: 50%; }
  .spinner { width: 28px; height: 28px; border: 3px solid var(--fill-strong); border-top-color: var(--text); border-radius: 50%; animation: spin 0.9s linear infinite; }
  @keyframes spin { to { rotate: 1turn; } }
  @media (prefers-reduced-motion: reduce) { *, ::before, ::after { transition: none !important; animation-duration: 0.01ms !important; animation-iteration-count: 1 !important; scroll-behavior: auto !important; } }
`;
