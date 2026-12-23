import { useEffect, useRef } from 'react';
import { EditorState } from '@codemirror/state';
import { EditorView } from '@codemirror/view';
import { MergeView, unifiedMergeView } from '@codemirror/merge';
import { languageFor, readOnlyCode } from './cm';

const collapse = { margin: 3, minSize: 6 };

/** Read-only diff editor. Created only when its section scrolls into view (see DiffList). */
export default function FileDiff({
  path,
  oldText,
  newText,
  mode,
}: {
  path: string;
  oldText: string;
  newText: string;
  mode: 'split' | 'unified';
}) {
  const host = useRef<HTMLDivElement>(null);
  useEffect(() => {
    let destroyed = false;
    let destroy = () => {};
    void languageFor(path).then((lang) => {
      if (destroyed || !host.current) return;
      const ext = [...readOnlyCode, lang];
      if (mode === 'split') {
        const mv = new MergeView({
          a: { doc: oldText, extensions: ext },
          b: { doc: newText, extensions: ext },
          parent: host.current,
          collapseUnchanged: collapse,
          gutter: true,
          highlightChanges: true,
        });
        destroy = () => mv.destroy();
      } else {
        const view = new EditorView({
          parent: host.current,
          state: EditorState.create({
            doc: newText,
            extensions: [
              ...ext,
              unifiedMergeView({
                original: oldText,
                mergeControls: false,
                collapseUnchanged: collapse,
                gutter: true,
              }),
            ],
          }),
        });
        destroy = () => view.destroy();
      }
    });
    return () => {
      destroyed = true;
      destroy();
    };
  }, [path, oldText, newText, mode]);
  return <div ref={host} className="cm-host" data-testid="cm-diff" />;
}
