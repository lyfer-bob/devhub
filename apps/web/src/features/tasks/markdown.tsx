import { createContext, memo, useContext, type MouseEvent, type ReactNode } from 'react';
import { t } from '@devhub/shared';
import { openExternal } from '../../lib/external';
import { CodeBlock } from './CodeBlock';
import { NotionImage } from './NotionImage';
import { filePath, looksLikePath } from './mdlinks';
import './markdown.css';

// Notion page body (Notion-flavoured markdown) or Claude's answer → React elements. Built from
// text nodes only, never as HTML, so untrusted content cannot inject markup or scripts.

export type MdBlock =
  | { kind: 'h'; level: 1 | 2 | 3; text: string }
  | { kind: 'p'; text: string }
  | { kind: 'li'; depth: number; marker: string; text: string }
  | { kind: 'todo'; depth: number; done: boolean; text: string }
  | { kind: 'quote'; text: string }
  | { kind: 'code'; lang: string; text: string }
  | { kind: 'table'; head: string[]; rows: string[][] }
  | { kind: 'hr' }
  | { kind: 'img'; alt: string; block: string }
  | { kind: 'gap' };

/** An image the core rewrote for us (`![alt](notion-image:<block id>)`). Never a URL. */
const NOTION_IMAGE =
  /^\s*!\[([^\]\n]*)\]\(notion-image:([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})\)\s*$/;

const NOTION_TAG =
  /<\/?(callout|details|summary|table|tr|td|th|colgroup|col|columns|column|page|database|data-source|empty-block|toggle|span|br|mention-[a-z-]+|audio|video|file|pdf|image|unknown|synced_block|synced-block|table_of_contents|meeting-notes)(\s[^<>]*)?\/?>/gi;

/** Notion tags (<callout>, <details>, <mention-page …>…) and colour attributes, as plain text. */
function clean(line: string): string {
  return line.replace(NOTION_TAG, '').replace(/\s*\{(color|toggle)="[^"]*"\}/g, '');
}

function depthOf(indent: string): number {
  let d = 0;
  for (const ch of indent) d += ch === '\t' ? 1 : 0.5;
  return Math.min(6, Math.floor(d));
}

/** `| a | b \| c |` → ["a", "b | c"] */
const cells = (line: string) =>
  line
    .trim()
    .replace(/^\||(?<!\\)\|$/g, '')
    .split(/(?<!\\)\|/)
    .map((c) => c.trim().replace(/\\\|/g, '|'));
const isTableRule = (line: string | undefined) =>
  !!line && line.includes('|') && /^\s*\|?(\s*:?-+:?\s*\|)*\s*:?-+:?\s*\|?\s*$/.test(line);

/** `notion`: Notion's own tags are dropped. Elsewhere a tag is just text. */
export function parseMarkdown(md: string, notion = true): MdBlock[] {
  const out: MdBlock[] = [];
  const lines = md.replace(/\r\n?/g, '\n').split('\n');
  for (let i = 0; i < lines.length; i++) {
    const raw = lines[i]!;
    const fence = /^(\s*)(`{3,}|~{3,})\s*([^\s`]*)[^`]*$/.exec(raw);
    if (fence) {
      const [, indent, marks, lang] = fence as unknown as [string, string, string, string];
      const ends = (l: string) => {
        const s = l.trim();
        return s.length >= marks.length && s === marks[0]!.repeat(s.length);
      };
      const body: string[] = [];
      // Inside a list the whole block is indented; that is not part of the code.
      for (i++; i < lines.length && !ends(lines[i]!); i++)
        body.push(lines[i]!.startsWith(indent) ? lines[i]!.slice(indent.length) : lines[i]!);
      out.push({ kind: 'code', lang, text: body.join('\n') });
      continue;
    }
    if (raw.trimStart().startsWith('|') && isTableRule(lines[i + 1])) {
      const head = cells(raw);
      const rows: string[][] = [];
      for (i += 2; i < lines.length && lines[i]!.trimStart().startsWith('|'); i++)
        rows.push(cells(lines[i]!));
      i--;
      out.push({ kind: 'table', head, rows });
      continue;
    }
    const line = notion ? clean(raw) : raw;
    let m: RegExpExecArray | null;
    if (!line.trim()) {
      if (out.length && out[out.length - 1]!.kind !== 'gap') out.push({ kind: 'gap' });
    } else if ((m = NOTION_IMAGE.exec(line)))
      out.push({ kind: 'img', alt: m[1]!.trim(), block: m[2]! });
    else if ((m = /^\s*(#{1,6})\s+(.*)$/.exec(line)))
      out.push({ kind: 'h', level: Math.min(3, m[1]!.length) as 1 | 2 | 3, text: m[2]! });
    else if ((m = /^(\s*)[-*+]\s+\[( |x|X)\]\s*(.*)$/.exec(line)))
      out.push({ kind: 'todo', depth: depthOf(m[1]!), done: m[2] !== ' ', text: m[3]! });
    else if ((m = /^(\s*)[-*+]\s+(.*)$/.exec(line)))
      out.push({ kind: 'li', depth: depthOf(m[1]!), marker: '•', text: m[2]! });
    else if ((m = /^(\s*)(\d+)[.)]\s+(.*)$/.exec(line)))
      out.push({ kind: 'li', depth: depthOf(m[1]!), marker: `${m[2]}.`, text: m[3]! });
    else if ((m = /^\s*>\s?(.*)$/.exec(line))) out.push({ kind: 'quote', text: m[1]! });
    else if (/^\s*(-{3,}|\*{3,}|_{3,})\s*$/.test(line)) out.push({ kind: 'hr' });
    else {
      // An indented line under a list item belongs to that item.
      const item = out.findLast((b) => b.kind !== 'gap');
      const under = !notion && /^\s{2,}/.test(line) && item?.kind === 'li' ? item : null;
      if (under) out.push({ kind: 'li', depth: under.depth, marker: '', text: line.trim() });
      else out.push({ kind: 'p', text: line.trim() });
    }
  }
  while (out.length && out[out.length - 1]!.kind === 'gap') out.pop();
  return out;
}

const INLINE =
  /`([^`]+)`|\*\*(.+?)\*\*|~~(.+?)~~|\[([^\]]+)\]\((<[^<>\n]+>|(?:[^()\s]|\([^()\s]*\))+)\)|(?<![\w*])\*(?!\s)([^*]+?)\*(?![\w*])|(https?:\/\/[^\s<>()`\u0E00-\u0E7F]*[^\s<>()`\u0E00-\u0E7F.,;:!?'"*\]])/g;

function unescape(s: string): string {
  return s.replace(/\\([\\`*_{}[\]()#+\-.!|~<>$])/g, '$1');
}

function safeHref(url: string): string | null {
  try {
    const u = new URL(url);
    return u.protocol === 'https:' || u.protocol === 'http:' ? u.href : null;
  } catch {
    return null;
  }
}

export interface LinkHandlers {
  web(e: MouseEvent, url: string): void;
  file(path: string): void;
}
/** Claude's answers: how links open there, and file paths become links too. */
export const MdLinks = createContext<LinkHandlers | null>(null);

function FileLink({ path, children }: { path: string; children: ReactNode }) {
  const links = useContext(MdLinks);
  if (!links) return children;
  return (
    <button type="button" className="md-file" title={path} onClick={() => links.file(path)}>
      {children}
    </button>
  );
}

function WebLink({ href, children }: { href: string; children: ReactNode }) {
  const links = useContext(MdLinks);
  return (
    <a
      href={href}
      target="_blank"
      rel="noreferrer noopener"
      onClick={(e) => (links ? links.web(e, href) : openExternal(e, href))}
    >
      {children}
    </a>
  );
}

function Code({ text }: { text: string }) {
  const code = <code>{text}</code>;
  const url = /^https?:\/\/\S+$/.test(text) ? safeHref(text) : null;
  if (url) return <WebLink href={url}>{code}</WebLink>;
  return looksLikePath(text) ? <FileLink path={text}>{code}</FileLink> : code;
}

/** Inline markdown: `code`, **bold**, *italic*, ~~strike~~, [links](url) and bare URLs. */
export function inline(text: string): ReactNode[] {
  const out: ReactNode[] = [];
  let last = 0;
  let k = 0;
  for (const m of text.matchAll(INLINE)) {
    if (m.index > last) out.push(unescape(text.slice(last, m.index)));
    const [, code, bold, strike, linkText, linkUrl, em, bare] = m;
    if (code !== undefined) out.push(<Code key={k++} text={code} />);
    else if (bold !== undefined) out.push(<strong key={k++}>{inline(bold)}</strong>);
    else if (strike !== undefined) out.push(<s key={k++}>{inline(strike)}</s>);
    else if (em !== undefined) out.push(<em key={k++}>{inline(em)}</em>);
    else {
      const label = linkText ?? bare!;
      const target = (linkUrl ?? bare!).replace(/^<|>$/g, '');
      const href = safeHref(target);
      const path = href ? null : filePath(target);
      if (href)
        out.push(
          <WebLink key={k++} href={href}>
            {linkText !== undefined ? inline(label) : label}
          </WebLink>,
        );
      else if (path)
        out.push(
          <FileLink key={k++} path={path}>
            {/* No nested link when the label is itself a path in backticks. */}
            {unescape(label.replace(/^`|`$/g, ''))}
          </FileLink>,
        );
      else out.push(unescape(label));
    }
    last = m.index + m[0].length;
  }
  if (last < text.length) out.push(unescape(text.slice(last)));
  return out;
}

/** `pageId`: images are loaded from that Notion page (task drawer only); elsewhere they show as
 *  their caption. */
export const Markdown = memo(function Markdown({
  text,
  pageId,
  notion = true,
}: {
  text: string;
  pageId?: string;
  notion?: boolean;
}) {
  const blocks = parseMarkdown(text, notion);
  const pad = notion ? 22 : 26;
  return (
    <div className={notion ? 'md' : 'md md-chat'}>
      {blocks.map((b, i) => {
        switch (b.kind) {
          case 'h': {
            const H = `h${b.level + 1}` as 'h2' | 'h3' | 'h4';
            return <H key={i}>{inline(b.text)}</H>;
          }
          case 'p':
            return <p key={i}>{inline(b.text)}</p>;
          case 'li':
            return (
              <div key={i} className="md-li" style={{ paddingLeft: pad + b.depth * pad }}>
                <span className="md-mark">{b.marker}</span>
                <span>{inline(b.text)}</span>
              </div>
            );
          case 'todo':
            return (
              <div key={i} className="md-li" style={{ paddingLeft: pad + b.depth * pad }}>
                <span className="md-mark">{b.done ? '☑' : '☐'}</span>
                <span className={b.done ? 'md-done' : undefined}>{inline(b.text)}</span>
              </div>
            );
          case 'quote':
            return <blockquote key={i}>{inline(b.text)}</blockquote>;
          case 'code':
            return !notion ? (
              <CodeBlock key={i} lang={b.lang} text={b.text} />
            ) : (
              <pre key={i} className="md-code">
                <code>{b.text}</code>
              </pre>
            );
          case 'table':
            return (
              <div key={i} className="md-table">
                <table>
                  <thead>
                    <tr>
                      {b.head.map((c, j) => (
                        <th key={j}>{inline(c)}</th>
                      ))}
                    </tr>
                  </thead>
                  <tbody>
                    {b.rows.map((r, n) => (
                      <tr key={n}>
                        {r.map((c, j) => (
                          <td key={j}>{inline(c)}</td>
                        ))}
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            );
          case 'hr':
            return <hr key={i} />;
          case 'img':
            return pageId ? (
              <NotionImage key={i} pageId={pageId} block={b.block} alt={b.alt} />
            ) : (
              <p key={i} className="muted">
                🖼 {b.alt || t('Image', 'รูปภาพ')}
              </p>
            );
          case 'gap':
            return <div key={i} className="md-gap" />;
        }
      })}
    </div>
  );
});
