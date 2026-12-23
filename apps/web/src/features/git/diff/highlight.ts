import { LanguageDescription } from '@codemirror/language';
import { languages } from '@codemirror/language-data';
import { highlightCode, tagHighlighter, tags as t } from '@lezer/highlight';
import './highlight.css';

// Loads with the code editor or the first code block, never with the app itself.

/** Syntax colours (highlight.css) from the design tokens, so dark/light both work. */
export const highlighter = tagHighlighter([
  { tag: [t.keyword, t.operatorKeyword, t.modifier, t.self], class: 'tk-kw' },
  { tag: [t.string, t.special(t.string), t.regexp], class: 'tk-str' },
  { tag: [t.number, t.bool, t.null, t.atom], class: 'tk-num' },
  { tag: [t.comment, t.lineComment, t.blockComment], class: 'tk-com' },
  { tag: [t.function(t.variableName), t.function(t.propertyName)], class: 'tk-fn' },
  { tag: [t.typeName, t.className, t.tagName], class: 'tk-ty' },
  { tag: t.inserted, class: 'tk-str' },
  { tag: t.deleted, class: 'tk-del' },
  { tag: t.heading, class: 'tk-h' },
]);

/** [text, class] pieces of a code block, or null when its language is unknown. */
export async function highlight(code: string, lang: string): Promise<[string, string][] | null> {
  const desc =
    LanguageDescription.matchLanguageName(languages, lang, false) ??
    LanguageDescription.matchFilename(languages, `x.${lang}`);
  if (!desc) return null;
  const { language } = await desc.load();
  const out: [string, string][] = [];
  highlightCode(
    code,
    language.parser.parse(code),
    highlighter,
    (text, cls) => out.push([text, cls]),
    () => out.push(['\n', '']),
  );
  return out;
}
