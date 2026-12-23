/// <reference types="node" />
import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';

// WCAG AA: normal text needs 4.5:1. Every colour used for text must pass on every surface
// (page, panel, inputs, hover rows) in both themes.

const css = readFileSync(new URL('./styles/tokens.css', import.meta.url), 'utf8');
const [darkCss, lightCss] = css.split("[data-theme='light']") as [string, string];

function tokens(block: string): Record<string, string> {
  return Object.fromEntries(
    [...block.matchAll(/--([\w-]+):\s*(#[0-9a-f]{6})\b/gi)].map((m) => [m[1]!, m[2]!]),
  );
}
const channel = (h: string, i: number) => {
  const c = parseInt(h.slice(i, i + 2), 16) / 255;
  return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
};
const lum = (h: string) => 0.2126 * channel(h, 1) + 0.7152 * channel(h, 3) + 0.0722 * channel(h, 5);
function contrast(a: string, b: string) {
  const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p) as [number, number];
  return (x + 0.05) / (y + 0.05);
}

const TEXT = [
  'text',
  'muted',
  'faint',
  'accent-text',
  'green',
  'yellow',
  'red',
  'blue',
  'code-type',
];
const SURFACES = ['bg', 'panel', 'panel2', 'panel3'];

describe.each([
  ['dark', tokens(darkCss)],
  ['light', tokens(lightCss)],
])('%s theme', (_name, t) => {
  it.each(TEXT)('--%s is readable on every surface', (fg) => {
    for (const bg of SURFACES) expect(contrast(t[fg]!, t[bg]!)).toBeGreaterThanOrEqual(4.5);
  });
  it('white text on the accent button', () => {
    expect(contrast('#ffffff', t['accent']!)).toBeGreaterThanOrEqual(4.5);
  });
});
