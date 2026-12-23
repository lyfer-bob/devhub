import { useEffect, useRef } from 'react';
import { Compartment, EditorState, type Extension } from '@codemirror/state';
import {
  EditorView,
  keymap,
  lineNumbers,
  highlightActiveLine,
  drawSelection,
} from '@codemirror/view';
import { defaultKeymap, history, historyKeymap, indentWithTab } from '@codemirror/commands';
import {
  highlightSelectionMatches,
  openSearchPanel,
  search,
  searchKeymap,
} from '@codemirror/search';
import {
  bracketMatching,
  foldGutter,
  HighlightStyle,
  indentOnInput,
  LanguageDescription,
  syntaxHighlighting,
} from '@codemirror/language';
import { languages } from '@codemirror/language-data';
import { tags as t } from '@lezer/highlight';

export type CodeLang = 'json' | 'xml' | 'html' | 'javascript' | 'text';

const highlight = HighlightStyle.define([
  { tag: [t.keyword, t.operatorKeyword, t.modifier], color: 'var(--accent-text)' },
  { tag: [t.propertyName, t.attributeName], color: 'var(--accent-text)' },
  { tag: [t.string, t.special(t.string), t.regexp], color: 'var(--green)' },
  { tag: [t.number, t.atom], color: 'var(--yellow)' },
  { tag: [t.bool, t.null], color: 'var(--blue)' },
  { tag: [t.comment, t.lineComment, t.blockComment], color: 'var(--faint)', fontStyle: 'italic' },
  { tag: [t.tagName, t.typeName, t.className], color: 'var(--pink)' },
  { tag: t.function(t.variableName), color: 'var(--blue)' },
]);

const NAMES: Record<CodeLang, string | null> = {
  json: 'JSON',
  xml: 'XML',
  html: 'HTML',
  javascript: 'JavaScript',
  text: null,
};

async function load(lang: CodeLang): Promise<Extension> {
  const name = NAMES[lang];
  const d = name ? LanguageDescription.matchLanguageName(languages, name) : null;
  return d ? d.load().catch(() => []) : [];
}

/** CodeMirror 6 editor (own chunk). Used for request bodies, scripts and response bodies. */
/** CodeMirror draws its own cursor, black by default: make it follow the theme and blink. */
const caretTheme = EditorView.theme({
  '.cm-cursor, .cm-dropCursor': { borderLeftColor: 'var(--text)', borderLeftWidth: '2px' },
  '.cm-content': { caretColor: 'var(--text)' },
});

export default function CodeEditor({
  value,
  onChange,
  lang = 'text',
  readOnly = false,
  minHeight,
  searchRef,
  label,
}: {
  value: string;
  onChange?: (v: string) => void;
  lang?: CodeLang;
  readOnly?: boolean;
  minHeight?: number;
  /** Receives a function that opens the search panel. */
  searchRef?: (open: () => void) => void;
  label?: string;
}) {
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const language = useRef(new Compartment());
  const onChangeRef = useRef(onChange);
  onChangeRef.current = onChange;

  useEffect(() => {
    const v = new EditorView({
      parent: host.current!,
      state: EditorState.create({
        doc: value,
        extensions: [
          lineNumbers(),
          foldGutter(),
          drawSelection(),
          caretTheme,
          highlightActiveLine(),
          bracketMatching(),
          indentOnInput(),
          history(),
          search({ top: true }),
          highlightSelectionMatches(),
          keymap.of([...defaultKeymap, ...historyKeymap, ...searchKeymap, indentWithTab]),
          syntaxHighlighting(highlight),
          EditorState.readOnly.of(readOnly),
          EditorView.editable.of(!readOnly),
          EditorView.lineWrapping,
          EditorView.contentAttributes.of(label ? { 'aria-label': label } : {}),
          language.current.of([]),
          EditorView.updateListener.of((u) => {
            if (u.docChanged) onChangeRef.current?.(u.state.doc.toString());
          }),
        ],
      }),
    });
    view.current = v;
    searchRef?.(() => openSearchPanel(v));
    return () => {
      v.destroy();
      view.current = null;
    };
    // The editor is created once; value/lang updates are applied below.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [readOnly]);

  useEffect(() => {
    const v = view.current;
    if (v && v.state.doc.toString() !== value)
      v.dispatch({ changes: { from: 0, to: v.state.doc.length, insert: value } });
  }, [value]);

  useEffect(() => {
    let live = true;
    void load(lang).then(
      (ext) => live && view.current?.dispatch({ effects: language.current.reconfigure(ext) }),
    );
    return () => {
      live = false;
    };
  }, [lang]);

  return <div ref={host} className="code-editor" style={{ minHeight }} data-testid="code-editor" />;
}
