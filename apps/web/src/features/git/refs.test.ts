import { describe, expect, it } from 'vitest';
import { setLang, type GitRef } from '@devhub/shared';
import { ago, branchStatus, refsBySha } from './refs';
import { graphWidth, LANE_X0, MAX_DRAWN_LANES, segPath } from './graph/GraphCell';
import { BOTTOM, TOP } from './graph/lanes';

const ref = (p: Partial<GitRef>): GitRef => ({
  name: 'x',
  kind: 'head',
  sha: 'a'.repeat(40),
  current: false,
  upstream: null,
  ahead: 0,
  behind: 0,
  upstreamGone: false,
  merged: false,
  date: 0,
  ...p,
});

describe('branchStatus', () => {
  it('shows ahead/behind against the upstream', () => {
    expect(branchStatus(ref({ upstream: 'origin/x', ahead: 3 }))).toBe('↑3');
    expect(branchStatus(ref({ upstream: 'origin/x', ahead: 1, behind: 2 }))).toBe('↑1 ↓2');
    expect(branchStatus(ref({ upstream: 'origin/x' }))).toBe('✓');
  });
  it('shows merged and gone', () => {
    expect(branchStatus(ref({ merged: true }))).toBe('merged');
    expect(branchStatus(ref({ upstream: 'origin/x', merged: true }))).toBe('merged');
    expect(branchStatus(ref({ upstream: 'origin/x', upstreamGone: true }))).toBe('gone');
    expect(branchStatus(ref({}))).toBe('');
  });
});

describe('refsBySha', () => {
  it('groups refs per commit with the current branch first', () => {
    const m = refsBySha({
      refs: [
        ref({ name: 'v1', kind: 'tag' }),
        ref({ name: 'origin/main', kind: 'remote' }),
        ref({ name: 'main', current: true }),
      ],
      head: null,
      headBranch: 'main',
      defaultBranch: 'main',
    });
    expect(m.get('a'.repeat(40))!.map((r) => r.name)).toEqual(['main', 'origin/main', 'v1']);
  });
});

describe('ago', () => {
  const now = Math.floor(Date.now() / 1000);
  it('adds "ago" only to relative values', () => {
    expect(ago(now - 3 * 86_400)).toBe('3 days ago');
    expect(ago(now - 2 * 3600)).toBe('2 h ago');
    expect(ago(now - 86_400)).toBe('yesterday');
    expect(ago(now - 400 * 86_400)).not.toMatch(/ago$/);
  });
  it('adds ที่แล้ว in Thai', () => {
    setLang('th');
    try {
      expect(ago(now - 3 * 86_400)).toBe('3 วันที่แล้ว');
      expect(ago(now - 86_400)).toBe('เมื่อวาน');
      expect(ago(now - 400 * 86_400)).not.toMatch(/ที่แล้ว$/);
    } finally {
      setLang('en');
    }
  });
});

describe('graph geometry', () => {
  it('draws straight and curved lane segments', () => {
    expect(segPath(TOP, 0, 0, 40)).toBe(`M${LANE_X0} 0V20`);
    expect(segPath(BOTTOM, 0, 0, 40)).toBe(`M${LANE_X0} 20V40`);
    expect(segPath(BOTTOM, 0, 1, 40)).toMatch(/^M14 20C14 30 30 30 30 40$/);
  });
  it('caps the drawn width', () => {
    expect(graphWidth(1000)).toBe(graphWidth(MAX_DRAWN_LANES));
  });
});
