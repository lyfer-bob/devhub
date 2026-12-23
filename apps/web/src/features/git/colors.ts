/** Branch lane colours (demo.html LANEC, extended). */
export const LANE_COLORS = [
  'var(--green)',
  'var(--accent)',
  'var(--yellow)',
  'var(--blue)',
  'var(--pink)',
  '#38bdf8',
  'var(--red)',
  'var(--accent-text)',
] as const;

export const laneColor = (i: number) => LANE_COLORS[i % LANE_COLORS.length]!;
