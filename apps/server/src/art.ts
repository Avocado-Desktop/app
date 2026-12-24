import { hash } from './catalog/seed.ts';

const PALETTES = [
  ['#f25f3a', '#2b1a3d', '#ffd9a0'], ['#1f6f78', '#f3e9d2', '#0f2a33'], ['#e8b23a', '#3b2a1a', '#fff3cf'],
  ['#6a4fb3', '#ff9e80', '#1d1633'], ['#2f8f5b', '#e9f5db', '#12301f'], ['#d8436b', '#ffe1e6', '#3a0f20'],
  ['#3d6fd6', '#ffd166', '#10204a'], ['#c9c2b4', '#d9532c', '#2a2723'],
] as const;

/** Deterministic cover art, so the catalog needs no image files. Same seed, same picture. */
export function coverSvg(seed: string): string {
  let state = hash(seed) || 1;
  const rnd = (n: number) => {
    state ^= state << 13; state ^= state >>> 17; state ^= state << 5; state >>>= 0;
    return state % n;
  };
  const [a, b, c] = PALETTES[rnd(PALETTES.length)]!;
  const shapes: string[] = [];
  switch (rnd(4)) {
    case 0: // concentric rings
      for (let i = 0, x = 60 + rnd(120), y = 60 + rnd(120); i < 7; i++)
        shapes.push(`<circle cx="${x}" cy="${y}" r="${210 - i * 30}" fill="${i % 2 ? a : b}"/>`);
      break;
    case 1: // quarter-circle tiles
      for (let y = 0; y < 3; y++) for (let x = 0; x < 3; x++)
        shapes.push(`<path transform="translate(${x * 80} ${y * 80}) rotate(${rnd(4) * 90} 40 40)" d="M0 0h80a80 80 0 0 1-80 80z" fill="${rnd(3) ? b : c}"/>`);
      break;
    case 2: // horizon bands with a sun
      shapes.push(`<circle cx="${70 + rnd(100)}" cy="105" r="${40 + rnd(30)}" fill="${b}"/>`);
      for (let i = 0; i < 6; i++) shapes.push(`<rect y="${120 + i * 21}" width="240" height="${6 + i * 2.6}" fill="${c}"/>`);
      break;
    default: // diagonal bars
      for (let i = 0, w = 14 + rnd(20); i < 9; i++)
        shapes.push(`<rect x="${i * 44 - 60}" y="-80" width="${w}" height="400" transform="rotate(28 120 120)" fill="${i % 3 ? b : c}"/>`);
  }
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 240 240" width="544" height="544"><rect width="240" height="240" fill="${a}"/>${shapes.join('')}</svg>`;
}
