import { useEffect, useRef } from 'react';
import * as Dialog from '@radix-ui/react-dialog';
import { EditorState, Text } from '@codemirror/state';
import { Decoration, EditorView } from '@codemirror/view';
import { t, type OpenedFile } from '@devhub/shared';
import { Button } from '@devhub/ui';
import { languageFor, readOnlyCode } from '../git/diff/cm';
import { openFile, useFileView } from './openLinks';

function Code({ file }: { file: OpenedFile }) {
  const host = useRef<HTMLDivElement>(null);
  useEffect(() => {
    let view: EditorView | null = null;
    let gone = false;
    void languageFor(file.path).then((lang) => {
      if (gone || !host.current) return;
      const doc = Text.of((file.text ?? '').split(/\r\n?|\n/));
      const at = file.line ? doc.line(Math.min(Math.max(1, file.line), doc.lines)).from : null;
      const mark = Decoration.line({ class: 'cm-target' });
      view = new EditorView({
        parent: host.current,
        state: EditorState.create({
          doc,
          extensions: [
            ...readOnlyCode,
            lang,
            EditorView.lineWrapping,
            at === null ? [] : EditorView.decorations.of(Decoration.set(mark.range(at))),
          ],
        }),
      });
      if (at !== null) view.dispatch({ effects: EditorView.scrollIntoView(at, { y: 'center' }) });
    });
    return () => {
      gone = true;
      view?.destroy();
    };
  }, [file]);
  return <div ref={host} className="cm-host file-view-b" />;
}

/** A text file Claude mentioned, read-only. */
export default function FileViewer() {
  const { file, projectId } = useFileView();
  const close = () => useFileView.setState({ file: null });
  return (
    <Dialog.Root open={!!file} onOpenChange={(o) => !o && close()}>
      <Dialog.Portal>
        <Dialog.Overlay className="overlay" />
        <Dialog.Content className="file-view" aria-describedby={undefined} data-testid="file-view">
          {file && (
            <>
              <div className="file-view-h">
                <Dialog.Title className="mono" title={file.path}>
                  {file.path.split(/[\\/]/).pop()}
                  {file.line ? `:${file.line}` : ''}
                </Dialog.Title>
                <span className="muted mono file-view-p">{file.path}</span>
                <Button size="sm" onClick={() => void openFile(projectId, file.path, true)}>
                  {t('Show in folder', 'เปิดโฟลเดอร์')}
                </Button>
                <Button size="sm" variant="ghost" aria-label={t('Close', 'ปิด')} onClick={close}>
                  ✕
                </Button>
              </div>
              <Code file={file} />
            </>
          )}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
