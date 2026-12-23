import { beforeEach, describe, expect, it } from 'vitest';
import {
  findMatches,
  findPattern,
  firstFrom,
  firstOpenFrom,
  onScreen,
  reveal,
  toRange,
} from './find';

const findRanges = (root: HTMLElement, q: string) => findMatches(root, q).list.map(toRange);

const found = (html: string, q: string) => {
  document.body.innerHTML = `<div id="r">${html}</div>`;
  return findRanges(document.getElementById('r')!, q).map((r) => r.toString());
};

describe('find in the chat', () => {
  beforeEach(() => {
    document.body.innerHTML = '';
  });

  it('ignores letter case and takes the query as plain text', () => {
    expect(found('<p>Limit limit LIMIT</p>', 'limit')).toEqual(['Limit', 'limit', 'LIMIT']);
    expect(found('<p>a.b(c) axb</p>', 'a.b(')).toEqual(['a.b(']);
    expect(found('<p>แก้ไขไฟล์ แล้วเปิดไฟล์</p>', 'ไฟล์')).toHaveLength(2);
    expect(findPattern('  ')).toBeNull();
  });

  it('matches across bold text and coloured code, not across paragraphs', () => {
    expect(found('<p>the <b>rate</b> limit</p>', 'the rate limit')).toEqual(['the rate limit']);
    expect(found('<pre><code><span>const</span> <span>a</span>=1</code></pre>', 't a=')).toEqual([
      't a=',
    ]);
    expect(found('<p>one</p><p>two</p>', 'onetwo')).toEqual([]);
  });

  it('leaves out labels and buttons, keeps file links', () => {
    const html =
      '<div class="who">Claude</div><p>Claude <button>Claude</button><button class="md-file">claude.ts</button></p>';
    expect(found(html, 'claude')).toEqual(['Claude', 'claude']);
  });

  it('opens a closed tool card to show a match inside it', () => {
    document.body.innerHTML =
      '<div id="r"><details><summary>Bash ls</summary><pre>app.ts</pre></details></div>';
    const root = document.getElementById('r')!;
    const details = document.querySelector('details')!;
    reveal(findRanges(root, 'bash')[0]!, root);
    expect(details.open).toBe(false);
    reveal(findRanges(root, 'app')[0]!, root);
    expect(details.open).toBe(true);
  });

  it('keeps its place while more letters are typed, or rows are added above', () => {
    document.body.innerHTML = '<div id="r"><p>ten</p><p>tea, team</p><p>teal</p></div>';
    const root = document.getElementById('r')!;
    const at = findMatches(root, 'te').list[2]!;
    expect(toRange(at).startOffset).toBe(5);
    expect(firstFrom(findMatches(root, 'tea'), at)).toBe(1);
    root.insertAdjacentHTML('afterbegin', '<p>tea</p>');
    expect(firstFrom(findMatches(root, 'tea'), at)).toBe(2);
    expect(firstFrom(findMatches(root, 'ten'), at)).toBe(-1);
  });

  it('while typing, goes to text that can be seen before opening a closed card', () => {
    document.body.innerHTML =
      '<div id="r"><details><summary>sed</summary><pre>state</pre></details><p>state</p></div>';
    const root = document.getElementById('r')!;
    const at = findMatches(root, 's').list[0]!;
    expect(firstOpenFrom(findMatches(root, 'st'), at)).toBe(1);
    root.querySelector('p')!.remove();
    expect(firstOpenFrom(findMatches(root, 'st'), at)).toBe(0);
  });

  it('paints only what is on screen: not far blocks, nor closed cards', () => {
    document.body.innerHTML =
      '<div id="r"><p>x far</p><p>x near</p><details><summary>x card</summary><pre>x in</pre></details></div>';
    const root = document.getElementById('r')!;
    const rect = (top: number, bottom: number) => () =>
      ({ top, bottom, height: bottom - top }) as DOMRect;
    root.getBoundingClientRect = rect(0, 500);
    const [far, near, card, inside] = ['p', 'p + p', 'summary', 'pre'].map((s) =>
      root.querySelector(s)!,
    );
    far!.getBoundingClientRect = rect(-900, -880);
    for (const el of [near!, card!, inside!]) el.getBoundingClientRect = rect(10, 30);
    const old = Range.prototype.getBoundingClientRect;
    Range.prototype.getBoundingClientRect = rect(10, 30);
    const texts = () =>
      onScreen(findMatches(root, 'x'), root).map((m) => m.node.parentElement!.textContent);
    expect(texts()).toEqual(['x near', 'x card']);
    root.querySelector('details')!.open = true;
    expect(texts()).toEqual(['x near', 'x card', 'x in']);
    Range.prototype.getBoundingClientRect = old;
  });
});
