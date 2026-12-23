import * as Dialog from '@radix-ui/react-dialog';
import { PAGES, pageSub, t } from '@devhub/shared';
import { Kbd } from '@devhub/ui';
import { useUi } from '../stores/ui';

const isMac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform);
const MOD = isMac ? '⌘' : 'Ctrl';

const general = (): [string[], string][] => [
  [
    [MOD, 'K'],
    t(
      'Open the command palette (search pages, tasks, requests, sessions, meetings)',
      'เปิด command palette (ค้นหาหน้า, task, request, session, ประชุม)',
    ),
  ],
  [['?'], t('All keyboard shortcuts (this dialog)', 'คีย์ลัดทั้งหมด (หน้านี้)')],
  [['Esc'], t('Close dialog / palette', 'ปิดหน้าต่าง / palette')],
  [[MOD, 'Enter'], t('Send request (API page)', 'ส่ง request (หน้า API)')],
  [
    ['Enter'],
    t(
      'Send message (Claude page) · Shift+Enter for a new line',
      'ส่งข้อความ (หน้า Claude) · Shift+Enter ขึ้นบรรทัดใหม่',
    ),
  ],
  [
    [MOD, 'F'],
    t(
      'Find text in the open session (Claude page) · Enter / Shift+Enter for next / previous',
      'ค้นหาข้อความใน session ที่เปิดอยู่ (หน้า Claude) · Enter / Shift+Enter ไปอันถัดไป / ก่อนหน้า',
    ),
  ],
  [[MOD, 'S'], t('Save request (API page)', 'บันทึก request (หน้า API)')],
];

/** "?" anywhere (outside text fields) lists every shortcut. */
export function ShortcutsDialog() {
  const open = useUi((s) => s.shortcutsOpen);
  const setOpen = useUi((s) => s.setShortcuts);
  return (
    <Dialog.Root open={open} onOpenChange={setOpen}>
      <Dialog.Portal>
        <Dialog.Overlay className="overlay" />
        <Dialog.Content
          className="dialog-sm shortcuts"
          data-testid="shortcuts"
          aria-describedby={undefined}
        >
          <Dialog.Title style={{ fontSize: 'var(--fs-md)' }}>
            {t('Keyboard shortcuts', 'คีย์ลัด')}
          </Dialog.Title>
          <div className="shortcuts-grid">
            <div>
              <h4>{t('General', 'ทั่วไป')}</h4>
              {general().map(([keys, label]) => (
                <div className="sc-row" key={label}>
                  <span>{label}</span>
                  <span className="sc-keys">
                    {keys.map((k) => (
                      <Kbd key={k}>{k}</Kbd>
                    ))}
                  </span>
                </div>
              ))}
            </div>
            <div>
              <h4>{t('Go to page (press G, then a letter)', 'ไปที่หน้า (กด G แล้วตามด้วยตัวอักษร)')}</h4>
              {PAGES.map((p) => (
                <div className="sc-row" key={p.id}>
                  <span>
                    {p.name} <span className="muted">· {pageSub(p)}</span>
                  </span>
                  <span className="sc-keys">
                    <Kbd>G</Kbd>
                    <Kbd>{p.goKey.toUpperCase()}</Kbd>
                  </span>
                </div>
              ))}
            </div>
          </div>
          <div className="row" style={{ justifyContent: 'flex-end', marginTop: 12 }}>
            <Dialog.Close className="btn sm">{t('Close', 'ปิด')}</Dialog.Close>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
