import { useEffect, useState } from 'react';
import * as Dialog from '@radix-ui/react-dialog';
import { t } from '@devhub/shared';
import { useConfirm } from '../stores/confirm';

export function ConfirmHost() {
  const req = useConfirm((s) => s.req);
  const [checked, setChecked] = useState(false);
  const [text, setText] = useState('');
  useEffect(() => {
    setChecked(false);
    setText('');
  }, [req]);
  const ready = !req?.input || text.trim() !== '';
  const done = (ok: boolean) => {
    req?.resolve({ ok, checked: ok && checked, text: ok ? text : '' });
    useConfirm.setState({ req: null });
  };
  return (
    <Dialog.Root open={!!req} onOpenChange={(o) => !o && done(false)}>
      <Dialog.Portal>
        <Dialog.Overlay className="overlay confirm-overlay" />
        <Dialog.Content
          className="dialog-sm confirm"
          role="alertdialog"
          aria-describedby={undefined}
          data-testid="confirm"
        >
          <Dialog.Title style={{ fontSize: 'var(--fs-md)' }}>{req?.title}</Dialog.Title>
          {req?.body && <p className="muted confirm-body">{req.body}</p>}
          {req?.input && (
            <input
              className="input"
              style={{ width: '100%' }}
              aria-label={req.input}
              placeholder={req.input}
              value={text}
              onChange={(e) => setText(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter' && !e.nativeEvent.isComposing && ready) done(true);
              }}
              autoFocus
            />
          )}
          {req?.check && (
            <label className="row confirm-check">
              <input
                type="checkbox"
                checked={checked}
                onChange={(e) => setChecked(e.target.checked)}
              />
              {req.check}
            </label>
          )}
          <div className="row confirm-acts">
            <button className="btn" onClick={() => done(false)}>
              {t('Cancel', 'ยกเลิก')}
            </button>
            <button
              className={req?.danger ? 'btn danger' : 'btn primary'}
              onClick={() => done(true)}
              disabled={!ready}
              autoFocus={!req?.input}
            >
              {req?.ok ?? t('OK', 'ตกลง')}
            </button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
