import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from 'react';
import { t } from '@devhub/shared';
import {
  findMatches,
  firstFrom,
  firstOpenFrom,
  firstOnScreen,
  onScreen,
  reveal,
  toRange,
  type Found,
  type Match,
} from './find';

/** Older WebKit (macOS before 14.2) cannot paint highlights: the block of the match is outlined. */
const canPaint = typeof Highlight !== 'undefined' && !!CSS.highlights;
// The same two objects all the time, emptied and filled: when a highlight is replaced by a new
// one, WebKit leaves the old one's colour on the page.
const all = canPaint ? new Highlight() : null;
const current = canPaint ? new Highlight() : null;
if (current) current.priority = 1;

function clearPaint() {
  all?.clear();
  current?.clear();
  document.querySelector('[data-found]')?.removeAttribute('data-found');
}

function paint(shown: Match[], now: Match | undefined) {
  clearPaint();
  if (!now) return;
  if (!all || !current) {
    now.node.parentElement?.setAttribute('data-found', '');
    return;
  }
  for (const m of shown) if (m !== now) all.add(toRange(m));
  current.add(toRange(now));
}

/** The rows of the chat that are not on the page, and how to get them there. */
export interface Outside {
  /** The rows that are on the page: `from` up to, not including, `to`. */
  from: number;
  to: number;
  /** How many matches there are above and below those. */
  before: (query: string) => number;
  after: (query: string) => number;
  /** The first row with a match from `start` on, going down (1) or up (-1); -1: none. */
  next: (query: string, start: number, by: 1 | -1) => number;
  /** Puts this row on the page. */
  show: (row: number) => void;
}

const rowOf = (m: Match) =>
  Number(m.node.parentElement?.closest<HTMLElement>('[data-row]')?.dataset.row ?? -1);

const NOTHING: Found = { list: [], runs: [] };

/** Cmd/Ctrl+F opens the bar, and pressed again goes back to its text. Dialogs keep their own. */
export function useFindKey(open: () => void) {
  const ref = useRef(open);
  useEffect(() => {
    ref.current = open;
  });
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.metaKey || e.ctrlKey) || e.altKey || e.shiftKey || e.key.toLowerCase() !== 'f')
        return;
      if (e.defaultPrevented || document.querySelector('[role="dialog"]')) return;
      e.preventDefault();
      ref.current();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);
}

/** The find box over the chat: count, previous, next, close. */
export function FindBar({
  box,
  asked,
  rows,
  onClose,
}: {
  box: RefObject<HTMLDivElement | null>;
  /** Goes up each time the shortcut is pressed. */
  asked: number;
  rows: Outside;
  onClose: () => void;
}) {
  const input = useRef<HTMLInputElement>(null);
  const [query, setQuery] = useState('');
  const [view, setView] = useState({ at: -1, count: 0 });
  const outside = useRef(rows);
  useLayoutEffect(() => {
    outside.current = rows;
  });
  const state = useRef({
    found: NOTHING,
    at: -1,
    /** Matches above and below the rows that are on the page. */
    before: 0,
    after: 0,
    /** A row asked for, and which way to go on from it: shown once it is on the page. */
    goto: null as { row: number; by: 1 | -1 } | null,
  });

  useEffect(() => input.current?.select(), [asked]);
  useEffect(() => {
    if (all && current) {
      CSS.highlights.set('chat-find', all);
      CSS.highlights.set('chat-find-current', current);
    }
    return () => {
      clearPaint();
      if (canPaint) {
        CSS.highlights.delete('chat-find');
        CSS.highlights.delete('chat-find-current');
      }
    };
  }, []);

  const repaint = () => {
    const { found, at } = state.current;
    const now = found.list[at];
    paint(now && canPaint && box.current ? onScreen(found, box.current) : [], now);
  };

  const show = (at: number, scroll: boolean) => {
    const s = state.current;
    s.at = at;
    setView({ at: s.before + at, count: s.before + s.found.list.length + s.after });
    const now = s.found.list[at];
    if (scroll && now && box.current) reveal(toRange(now), box.current);
    repaint();
  };

  /** Goes to the next row with a match that is not on the page; false when there is none. */
  const jump = (start: number, by: 1 | -1) => {
    const row = outside.current.next(query, start, by);
    if (row < 0) return false;
    state.current.goto = { row, by };
    outside.current.show(row);
    return true;
  };

  /** `fresh`: the text to find changed. */
  const search = (fresh: boolean) => {
    const root = box.current;
    if (!root) return;
    const s = state.current;
    const was = s.found.list[s.at];
    s.found = findMatches(root, query);
    s.before = outside.current.before(query);
    s.after = outside.current.after(query);
    const { list } = s.found;
    const { from, to } = outside.current;
    if (s.goto) {
      const { row, by } = s.goto;
      if (row < from || row >= to) return; // not on the page yet
      s.goto = null;
      const at =
        by > 0
          ? list.findIndex((m) => rowOf(m) >= row)
          : list.findLastIndex((m) => rowOf(m) <= row);
      if (at >= 0) return show(at, true);
      // The text of that row is not on the page as it was written: look further.
      if (jump(by > 0 ? to : from - 1, by)) return;
      return show(list.length ? 0 : -1, true);
    }
    if (!list.length) {
      show(-1, false);
      if (fresh) void (jump(from - 1, -1) || jump(to, 1));
      return;
    }
    // Same place as before, also when rows were added above it or a letter was added to it.
    const same = was?.node.isConnected ? firstFrom(s.found, was) : -1;
    if (!fresh) return show(same >= 0 ? same : Math.min(Math.max(s.at, 0), list.length - 1), false);
    const next = same >= 0 ? firstOpenFrom(s.found, was!) : firstOnScreen(s.found, root);
    show(next >= 0 ? next : list.length - 1, true);
  };

  // Other rows are on the page: before it is painted, so nothing is seen to jump.
  const first = useRef(true);
  useLayoutEffect(() => {
    if (!first.current) search(false);
    first.current = false;
    // eslint-disable-next-line react-hooks/exhaustive-deps -- typing is handled below
  }, [rows.from, rows.to]);

  useEffect(() => {
    const root = box.current;
    if (!root) return;
    state.current.goto = null;
    let fresh = true;
    let timer: ReturnType<typeof setTimeout> | undefined = setTimeout(run, 80);
    function run() {
      timer = undefined;
      search(fresh);
      fresh = false;
    }
    // Answers still coming in, older rows, another session: look again, also while it goes on.
    const changes = new MutationObserver(() => {
      timer ??= setTimeout(run, 150);
    });
    changes.observe(root, { childList: true, characterData: true, subtree: true });
    let frame = 0;
    const moved = () => {
      frame ||= requestAnimationFrame(() => {
        frame = 0;
        repaint();
      });
    };
    // Neither event bubbles: long outputs scroll by themselves, cards open and close.
    root.addEventListener('scroll', moved, { capture: true, passive: true });
    root.addEventListener('toggle', moved, true);
    window.addEventListener('resize', moved);
    return () => {
      clearTimeout(timer);
      cancelAnimationFrame(frame);
      changes.disconnect();
      root.removeEventListener('scroll', moved, true);
      root.removeEventListener('toggle', moved, true);
      window.removeEventListener('resize', moved);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- only a new query starts over
  }, [query]);

  const step = (by: 1 | -1) => {
    const { found, at, before, after } = state.current;
    const n = found.list.length;
    const { from, to } = outside.current;
    if (at + by >= 0 && at + by < n) return show(at + by, true);
    // Past the rows on the page: the next ones that way, or round to the other end.
    if (by < 0 ? before : after) return void jump(by < 0 ? from - 1 : to, by);
    if (by < 0 ? after : before) return void jump(by < 0 ? Infinity : 0, by);
    if (n) show((at + by + n) % n, true);
  };

  return (
    <div
      className="find-bar"
      role="search"
      data-testid="find-bar"
      onKeyDown={(e) => {
        const again = (e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'g';
        if (e.key === 'Escape') onClose();
        else if (
          again ||
          (e.key === 'Enter' && e.target === input.current && !e.nativeEvent.isComposing)
        )
          step(e.shiftKey ? -1 : 1);
        else return;
        e.preventDefault();
        e.stopPropagation();
      }}
    >
      <input
        ref={input}
        autoFocus
        value={query}
        onChange={(e) => setQuery(e.target.value)}
        placeholder={t('Find in this session', 'ค้นหาใน session นี้')}
        aria-label={t('Find in this session', 'ค้นหาใน session นี้')}
        spellCheck={false}
      />
      <span className="find-count" aria-live="polite" data-testid="find-count">
        {query.trim() && (view.count ? `${view.at + 1}/${view.count}` : t('No results', 'ไม่พบ'))}
      </span>
      <button
        type="button"
        disabled={!view.count}
        onClick={() => step(-1)}
        aria-label={t('Previous match', 'ก่อนหน้า')}
        title={t('Previous match (Shift+Enter)', 'ก่อนหน้า (Shift+Enter)')}
      >
        <Arrow d="M12 19V5M6 11l6-6 6 6" />
      </button>
      <button
        type="button"
        disabled={!view.count}
        onClick={() => step(1)}
        aria-label={t('Next match', 'ถัดไป')}
        title={t('Next match (Enter)', 'ถัดไป (Enter)')}
      >
        <Arrow d="M12 5v14M6 13l6 6 6-6" />
      </button>
      <button
        type="button"
        onClick={onClose}
        aria-label={t('Close find', 'ปิดการค้นหา')}
        title={t('Close (Esc)', 'ปิด (Esc)')}
      >
        <Arrow d="M6 6l12 12M18 6L6 18" />
      </button>
    </div>
  );
}

const Arrow = ({ d }: { d: string }) => (
  <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
    <path d={d} strokeLinecap="round" strokeLinejoin="round" />
  </svg>
);
