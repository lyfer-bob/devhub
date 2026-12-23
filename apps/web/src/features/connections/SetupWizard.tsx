import { useState } from 'react';
import * as Dialog from '@radix-ui/react-dialog';
import { Button } from '@devhub/ui';
import { CONNECTION_IDS, isConnected, t } from '@devhub/shared';
import { ConnectionCard } from './ConnectionCard';
import { connMeta } from './meta';
import { useConnectedCount, useConnections } from '../../shell/useConnections';
import { useUi } from '../../stores/ui';
import { toast } from '../../stores/toast';

/**
 * One step per service (Notion → Google → GitHub → Claude → Telegram). Any step can be skipped.
 * It opens only from the Connections page or the command palette, never by itself.
 */
export function SetupWizard() {
  const open = useUi((s) => s.wizardOpen);
  const setOpen = useUi((s) => s.setWizard);
  const [i, setI] = useState(0);
  const { data } = useConnections();
  const count = useConnectedCount() ?? 0;

  const id = CONNECTION_IDS[i]!;
  const c = data?.find((x) => x.id === id);
  const last = i === CONNECTION_IDS.length - 1;

  const close = (done: boolean) => {
    setOpen(false);
    setI(0);
    if (done)
      toast(
        t(
          `Setup done. ${count} of ${CONNECTION_IDS.length} services connected`,
          `ตั้งค่าเสร็จ เชื่อมต่อแล้ว ${count} จาก ${CONNECTION_IDS.length} บริการ`,
        ),
      );
  };

  return (
    <Dialog.Root open={open} onOpenChange={(o) => (o ? setOpen(true) : close(false))}>
      <Dialog.Portal>
        <Dialog.Overlay className="overlay" />
        <Dialog.Content className="wiz" aria-describedby={undefined} data-testid="wizard">
          <div className="wiz-h">
            <div className="hint">
              {t(
                `Setup · step ${i + 1} of ${CONNECTION_IDS.length}`,
                `ตั้งค่า · ขั้นที่ ${i + 1} จาก ${CONNECTION_IDS.length}`,
              )}
            </div>
            <Dialog.Title asChild>
              <h3>{t(`Connect ${connMeta()[id].name}`, `เชื่อมต่อ ${connMeta()[id].name}`)}</h3>
            </Dialog.Title>
            <div className="steps">
              {CONNECTION_IDS.map((k, j) => {
                const s = data?.find((x) => x.id === k);
                return (
                  <div
                    key={k}
                    className={`step${j === i ? ' cur' : s && isConnected(s) ? ' done' : ''}`}
                  />
                );
              })}
            </div>
          </div>
          {c && <ConnectionCard c={c} />}
          <div className="wiz-f">
            <Button variant="ghost" disabled={i === 0} onClick={() => setI(i - 1)}>
              {t('Back', 'ย้อนกลับ')}
            </Button>
            <span style={{ marginLeft: 'auto' }} />
            {!last && c && !isConnected(c) && (
              <Button variant="ghost" onClick={() => setI(i + 1)}>
                {t('Skip for now', 'ข้ามไปก่อน')}
              </Button>
            )}
            <Button variant="primary" onClick={() => (last ? close(true) : setI(i + 1))}>
              {last ? t('Finish', 'เสร็จสิ้น') : t('Next', 'ถัดไป')}
            </Button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
