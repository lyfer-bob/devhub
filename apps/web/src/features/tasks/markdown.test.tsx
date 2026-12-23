import { describe, expect, it } from 'vitest';
import { renderToStaticMarkup } from 'react-dom/server';
import { Markdown, MdLinks, parseMarkdown } from './markdown';
import { filePath, looksLikePath, notionPageId } from './mdlinks';

const SAMPLE = `## Background
- \`Feature_Code\` ที่ไม่รู้จัก — \`lib/a.dart:57-60\` (DEV-168)
\t- nested **bold** and *em*
## Scope
1. เติม \`mLog.warning('x')\` ก่อน \`continue\`
2. second
## Acceptance Criteria
- [ ] not done
- [x] done
<callout icon="💡">tip with [link](https://example.com) and [bad](javascript:alert(1))</callout>
\`\`\`dart
final a = 1; <b>
\`\`\`
---
> quote`;

describe('markdown', () => {
  it('parses Notion markdown into blocks', () => {
    const b = parseMarkdown(SAMPLE);
    expect(b.map((x) => x.kind)).toEqual([
      'h',
      'li',
      'li',
      'h',
      'li',
      'li',
      'h',
      'todo',
      'todo',
      'p',
      'code',
      'hr',
      'quote',
    ]);
    expect(b[2]).toMatchObject({ kind: 'li', depth: 1 });
    expect(b[4]).toMatchObject({ kind: 'li', marker: '1.' });
    expect(b[8]).toMatchObject({ kind: 'todo', done: true });
    expect(b[9]).toMatchObject({ kind: 'p', text: expect.stringContaining('tip with') });
    expect(b[10]).toMatchObject({ kind: 'code', lang: 'dart', text: 'final a = 1; <b>' });
  });

  it('renders inline code, emphasis and safe links only, as text', () => {
    const html = renderToStaticMarkup(<Markdown text={SAMPLE} />);
    expect(html).toContain('<h3>Background</h3>');
    expect(html).toContain('<code>Feature_Code</code>');
    expect(html).toContain('<strong>bold</strong>');
    expect(html).toContain('<em>em</em>');
    expect(html).toContain('href="https://example.com/"');
    expect(html).not.toContain('javascript:');
    expect(html).toContain('final a = 1; &lt;b&gt;');
    // Unknown tags stay visible text, never markup.
    const evil = renderToStaticMarkup(
      <Markdown text={'<script>alert(1)</script> <img src=x onerror=y>'} />,
    );
    expect(evil).not.toContain('<script');
    expect(evil).not.toContain('<img');
    expect(evil).toContain('&lt;script&gt;alert(1)&lt;/script&gt;');
  });

  it('turns only core-rewritten image lines into image blocks', () => {
    const B = 'eeeeeeee-0000-4000-8000-000000000001';
    const b = parseMarkdown(
      [
        `![ก่อนแก้](notion-image:${B})`,
        '![x](https://evil.example/p.png)',
        '![x](notion-image:../../users)',
        `text ![inline](notion-image:${B})`,
      ].join('\n'),
    );
    expect(b[0]).toEqual({ kind: 'img', alt: 'ก่อนแก้', block: B });
    expect(b.slice(1).every((x) => x.kind === 'p')).toBe(true);
    // Without a page (anywhere but the task drawer) no <img> is made, only the caption.
    const html = renderToStaticMarkup(<Markdown text={`![cap](notion-image:${B})`} />);
    expect(html).not.toContain('<img');
    expect(html).toContain('cap');
    // Outside images stay text/links, never <img>.
    expect(
      renderToStaticMarkup(<Markdown text="![x](https://evil.example/p.png)" pageId={B} />),
    ).not.toContain('<img');
  });
});

describe('answers from Claude', () => {
  const html = (text: string) =>
    renderToStaticMarkup(
      <MdLinks.Provider value={{ web: () => {}, file: () => {} }}>
        <Markdown text={text} notion={false} />
      </MdLinks.Provider>,
    );

  it('renders bold, lists, code and tables', () => {
    const out = html(
      '**Done**\n1. push `main`\n\n| Branch | Commit |\n| --- | :-: |\n| `a\\|b` | 1a2b |\nend',
    );
    expect(out).toContain('<strong>Done</strong>');
    expect(out).toContain('<span class="md-mark">1.</span>');
    expect(out).toContain('<th>Commit</th>');
    expect(out).toContain('<td><code>a|b</code></td><td>1a2b</td>');
    expect(out).toContain('<p>end</p>');
    expect(html('a | b\nnot a table')).not.toContain('<table');
  });

  it('keeps tags as text and never makes unsafe links', () => {
    expect(html('use <table> and <script>x</script>')).toContain('&lt;table&gt;');
    const bad = html('[a](javascript:alert(1)) [b](mailto:x@example.com) [c](#top) <b>');
    expect(bad).not.toMatch(/<a |<button/);
  });

  it('links files and urls, not other code', () => {
    const out = html(
      'See [the page](src/(auth)/page.tsx:12), `src/a.ts:3`, `TASK.md` and `foo.bar()`',
    );
    for (const p of ['src/(auth)/page.tsx:12', 'src/a.ts:3', 'TASK.md'])
      expect(out).toContain(`title="${p}"`);
    expect(out).toContain('<code>foo.bar()</code>');
    expect(out.match(/<button/g)).toHaveLength(3);
    expect(html('ดู https://example.com/a?b=1, นะ')).toContain('href="https://example.com/a?b=1"');
    expect(html('ที่https://example.com/aครับ')).toContain('href="https://example.com/a"');
    // The task drawer has no handler: paths stay text there.
    expect(renderToStaticMarkup(<Markdown text="`src/a.ts`" />)).not.toContain('<button');
  });

  it('parses fences inside lists, of any length, and text under an item', () => {
    expect(
      parseMarkdown('- a\n  more\n  ```ts\n  x\n    y\n  ```\n````md\n```\n````', false),
    ).toEqual([
      { kind: 'li', depth: 0, marker: '•', text: 'a' },
      { kind: 'li', depth: 0, marker: '', text: 'more' },
      { kind: 'code', lang: 'ts', text: 'x\n  y' },
      { kind: 'code', lang: 'md', text: '```' },
    ]);
  });
});

describe('link targets', () => {
  it('tells files from other links', () => {
    for (const p of [
      'a.ts',
      'src/a.ts:3',
      'src/a.ts#L3-L9',
      'C:\\x\\a.ts',
      'file:///tmp/a.ts',
      '/x/a.ts',
    ])
      expect(filePath(p), p).toBe(p);
    for (const p of [
      '#top',
      'mailto:a@example.com',
      'javascript:alert(1)',
      '//host/a',
      'data:x',
      '',
    ])
      expect(filePath(p), p).toBeNull();
    for (const p of ['src/a.ts', './a/b.rs:12', '~/x/y.md', 'package.json', 'TASK.md:4'])
      expect(looksLikePath(p), p).toBe(true);
    for (const p of ['origin/main', 'a.b', 'foo.bar()', 'pnpm test', '1.2.0', 'and/or'])
      expect(looksLikePath(p), p).toBe(false);
  });

  it('finds the page of a Notion link', () => {
    const id = '0123abcd-0123-4567-89ab-0123456789ab';
    const hex = id.replace(/-/g, '');
    for (const u of [
      `https://www.notion.so/acme/Fix-login-${hex}`,
      `https://www.notion.so/${hex}?pvs=4`,
      `https://app.notion.com/p/${id}`,
      `https://acme.notion.site/Page-${hex}#x`,
      `https://www.notion.so/acme/${'f'.repeat(32)}?v=1&p=${hex}`,
    ])
      expect(notionPageId(u), u).toBe(id);
    for (const u of [`https://notion.so.example.com/${hex}`, 'https://www.notion.so/acme', 'x'])
      expect(notionPageId(u), u).toBeNull();
  });
});
