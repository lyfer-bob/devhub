import { EditorState, type Extension } from '@codemirror/state';
import { EditorView, lineNumbers } from '@codemirror/view';
import { LanguageDescription, syntaxHighlighting } from '@codemirror/language';
import { languages } from '@codemirror/language-data';
import { highlighter } from './highlight';

/** Read-only code with line numbers. */
export const readOnlyCode: Extension[] = [
  EditorState.readOnly.of(true),
  EditorView.editable.of(false),
  lineNumbers(),
  syntaxHighlighting(highlighter),
  EditorView.theme({ '&': { backgroundColor: 'transparent' } }),
];

export async function languageFor(path: string): Promise<Extension> {
  const desc = LanguageDescription.matchFilename(languages, path);
  if (!desc) return [];
  try {
    return await desc.load();
  } catch {
    return [];
  }
}
