// Which rows of a long chat are on the page. A session can hold thousands of rows; WebKit takes
// seconds to lay all of them out and then scrolls badly, so only a stretch of them is there.

/** Rows shown at first. */
export const PAGE_ROWS = 100;
/** Rows added by each "Show earlier / later": more than this at once is a pause one can feel. */
const ADD_ROWS = 100;
/** Rows around a row that find goes to. */
const JUMP_ROWS = 60;
/** The most rows on the page: adding at one end takes away at the other. */
export const MAX_ROWS = 400;
/** While new rows come in, old ones leave this many at a time and not one by one. */
const STEP = 50;

export interface Stretch {
  from: number;
  /** Null: up to the newest row, also when more come in. */
  to: number | null;
}

/** The newest rows of `n`. */
export const newest = (n: number): Stretch => ({
  from: Math.max(0, Math.floor((n - PAGE_ROWS) / STEP) * STEP),
  to: null,
});

export function earlier(s: Stretch, n: number): Stretch {
  const from = Math.max(0, s.from - ADD_ROWS);
  return { from, to: (s.to ?? n) - from > MAX_ROWS ? from + MAX_ROWS : s.to };
}

export function later(s: Stretch, n: number): Stretch {
  const end = Math.min(n, (s.to ?? n) + ADD_ROWS);
  return { from: Math.max(s.from, end - MAX_ROWS), to: end === n ? null : end };
}

/** A stretch with row `i` in the middle. */
export function around(i: number, n: number): Stretch {
  const from = Math.max(0, Math.min(i - JUMP_ROWS / 2, n - JUMP_ROWS));
  return { from, to: from + JUMP_ROWS >= n ? null : from + JUMP_ROWS };
}
