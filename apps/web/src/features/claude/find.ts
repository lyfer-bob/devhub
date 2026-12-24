// Find text in the open chat, like a browser's "Find in page". Works on what is on the page, so a
// match can run across bold words, links and coloured code.

/** Labels and buttons are not part of the conversation. */
const SKIP =
  '.who, .thinking, .tools-h, .md-block-h, button:not(.md-file), textarea, input, select';
const BLOCK = 'p, li, h1, h2, h3, h4, h5, h6, pre, td, th, summary, blockquote, div';

/** The query as typed: any letter case, any run of spaces. Null when there is nothing to find. */
export function findPattern(query: string): RegExp | null {
  const words = query.trim().split(/\s+/).filter(Boolean);
  if (!words.length) return null;
  return new RegExp(
    words.map((w) => w.replace(/[\\^$.*+?()[\]{}|/]/g, '\\$&')).join('\\s+'),
    'giu',
  );
}

/** One match. Plain offsets: a Range is only made for the few that are shown (`toRange`). */
export interface Match {
  node: Text;
  start: number;
  endNode: Text;
  end: number;
}

/** The matches of one block of text: `list[from]` up to, not including, `list[to]`. */
interface Run {
  block: Element;
  /** The innermost card or group the block is folded in, if any. */
  fold: HTMLDetailsElement | null;
  from: number;
  to: number;
}

const foldOf = (el: Element): HTMLDetailsElement | null =>
  (el.closest('summary')?.parentElement!.parentElement ?? el).closest('details');
/** Folded away: its card is closed, or a group around that. */
const isHidden = (r: Run) => !!r.fold?.closest('details:not([open])');

export interface Found {
  list: Match[];
  runs: Run[];
}

export function toRange(m: Match): Range {
  const r = document.createRange();
  r.setStart(m.node, m.start);
  r.setEnd(m.endNode, m.end);
  return r;
}

/** Every match under `root`, in reading order. */
export function findMatches(root: HTMLElement, query: string): Found {
  const list: Match[] = [];
  const runs: Run[] = [];
  const re = findPattern(query);
  if (!re) return { list, runs };
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT, {
    acceptNode: (n) =>
      n instanceof Text
        ? NodeFilter.FILTER_ACCEPT
        : (n as Element).matches(SKIP)
          ? NodeFilter.FILTER_REJECT
          : NodeFilter.FILTER_SKIP,
  });
  let block: Element | null = null;
  let nodes: Text[] = [];
  /** Finds inside one block of text: a match never runs from one paragraph into the next. */
  const flush = () => {
    const text = nodes.map((n) => n.data).join('');
    const from = list.length;
    let i = 0;
    let before = 0;
    for (const m of text.matchAll(re)) {
      const end = m.index + m[0].length;
      while (before + nodes[i]!.length <= m.index) before += nodes[i++]!.length;
      let j = i;
      let at = before;
      while (at + nodes[j]!.length < end) at += nodes[j++]!.length;
      list.push({ node: nodes[i]!, start: m.index - before, endNode: nodes[j]!, end: end - at });
    }
    if (block && list.length > from) {
      runs.push({ block, fold: foldOf(block), from, to: list.length });
    }
    nodes = [];
  };
  while (walker.nextNode()) {
    const node = walker.currentNode as Text;
    const b = node.parentElement!.closest(BLOCK);
    if (b !== block) flush();
    block = b;
    if (node.length) nodes.push(node);
  }
  flush();
  return { list, runs };
}

/** The first index in [from, to) for which `ok` holds; `ok` never goes back to false. */
function firstWhere(from: number, to: number, ok: (i: number) => boolean) {
  while (from < to) {
    const mid = (from + to) >> 1;
    if (ok(mid)) to = mid;
    else from = mid + 1;
  }
  return from;
}

const rectOf = (m: Match) => toRange(m).getBoundingClientRect();

/** The first match at or below the top of what is on screen (-1: none). */
export function firstOnScreen({ list, runs }: Found, root: HTMLElement): number {
  const { top } = root.getBoundingClientRect();
  for (const r of runs) {
    if (isHidden(r)) continue;
    const b = r.block.getBoundingClientRect();
    if (!b.height || b.bottom <= top) continue;
    const i = b.top >= top ? r.from : firstWhere(r.from, r.to, (k) => rectOf(list[k]!).top >= top);
    if (i < r.to) return i;
  }
  return -1;
}

/** The first match at or after a place in the text (-1: none). */
export function firstFrom({ list }: Found, at: Match): number {
  const i = firstWhere(0, list.length, (k) => {
    const m = list[k]!;
    if (m.node === at.node) return m.start >= at.start;
    return !!(at.node.compareDocumentPosition(m.node) & Node.DOCUMENT_POSITION_FOLLOWING);
  });
  return i < list.length ? i : -1;
}

/** The same, but text that can be seen goes before text in a closed card. */
export function firstOpenFrom(found: Found, at: Match): number {
  const i = firstFrom(found, at);
  if (i < 0) return i;
  const run = found.runs.find((r) => r.to > i && !isHidden(r));
  return run ? Math.max(run.from, i) : i;
}

/**
 * The matches on screen, and a little around it. Only these are painted: WebKit takes about a
 * second to paint a chat with a thousand highlights, wherever they are.
 */
export function onScreen({ list, runs }: Found, root: HTMLElement, around = 200): Match[] {
  const view = root.getBoundingClientRect();
  const out: Match[] = [];
  for (const r of runs) {
    if (isHidden(r)) continue;
    const b = r.block.getBoundingClientRect();
    if (!b.height || b.bottom < view.top - around || b.top > view.bottom + around) continue;
    // A block can be a long output that scrolls by itself.
    const top = Math.max(b.top, view.top) - around;
    const bottom = Math.min(b.bottom, view.bottom) + around;
    const from = firstWhere(r.from, r.to, (k) => rectOf(list[k]!).bottom >= top);
    const to = firstWhere(from, r.to, (k) => rectOf(list[k]!).top > bottom);
    for (let k = from; k < to; k++) out.push(list[k]!);
  }
  return out;
}

/** Opens the closed tool card and group around the match, then scrolls every box around it to show it. */
export function reveal(range: Range, root: HTMLElement) {
  const el = range.startContainer.parentElement;
  for (let d = el && foldOf(el); d; d = foldOf(d.parentElement!)) d.open = true;
  for (let box = el; box; box = box === root ? null : box.parentElement) {
    if (box.scrollHeight <= box.clientHeight && box.scrollWidth <= box.clientWidth) continue;
    const r = range.getBoundingClientRect();
    const b = box.getBoundingClientRect();
    // The top of the chat is under the find bar.
    const top = box === root ? 60 : 0;
    if (r.top < b.top + top || r.bottom > b.bottom)
      box.scrollTop += r.top - b.top - box.clientHeight / 2;
    if (r.left < b.left || r.right > b.right)
      box.scrollLeft += r.left - b.left - box.clientWidth / 2;
  }
}
