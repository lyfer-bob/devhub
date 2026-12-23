import { useState, type FormEvent } from 'react';
import { t } from '@devhub/shared';
import { Button, Icon, Input, PasswordField, Spinner } from '@devhub/ui';
import { api } from '../../lib/api';
import { queryClient } from '../../lib/query';
import { toast } from '../../stores/toast';
import { errMsg } from '../claude/util';
import { calKey, useCalendar } from '../calendar/queries';

/** One-time: the Desktop-app OAuth client from Google Cloud Console. */
function ClientForm({ onDone }: { onDone?: () => void }) {
  const [id, setId] = useState('');
  const [secret, setSecret] = useState('');
  const [busy, setBusy] = useState(false);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    api.calendar
      .setClient({ clientId: id.trim(), clientSecret: secret.trim() })
      .then((s) => {
        queryClient.setQueryData(calKey, s);
        setSecret('');
        toast(
          t(
            'OAuth client saved (the secret is in the keychain)',
            'บันทึก OAuth client แล้ว (secret อยู่ใน Keychain)',
          ),
        );
        onDone?.();
      })
      .catch((err) => toast(errMsg(err), 'bad', 5000))
      .finally(() => setBusy(false));
  };
  return (
    <form onSubmit={submit} className="conn-b" style={{ padding: 0 }}>
      <label className="field-label" htmlFor="g-client-id">
        Client ID
      </label>
      <Input
        id="g-client-id"
        aria-label="Google OAuth Client ID"
        placeholder="xxxx.apps.googleusercontent.com"
        value={id}
        onChange={(e) => setId(e.target.value)}
        className="mono"
      />
      <label className="field-label" htmlFor="g-client-secret">
        Client secret
      </label>
      <PasswordField
        id="g-client-secret"
        aria-label="Google OAuth Client secret"
        placeholder="Client secret (GOCSPX-…)"
        value={secret}
        onChange={(e) => setSecret(e.target.value)}
      />
      <Button
        type="submit"
        variant="primary"
        style={{ justifyContent: 'center' }}
        disabled={busy || !id.trim()}
      >
        {t('Save OAuth client', 'บันทึก OAuth client')}
      </Button>
      <div className="hint">
        {t(
          'One-time setup: Google Cloud Console → enable the Google Calendar API → Google Auth Platform → Clients → Create client of type ',
          'ทำครั้งเดียว: Google Cloud Console → เปิด Google Calendar API → Google Auth Platform → Clients → Create client ชนิด ',
        )}
        <b>Desktop app</b>
        {t(
          ', then copy the Client ID and Client secret here · with an External audience, add your own email under Test users (free; you must sign in again every 7 days)',
          ' แล้วคัดลอก Client ID กับ Client secret มาวาง · Audience แบบ External ให้เพิ่มอีเมลตัวเองใน Test users (ฟรี ต้อง Sign in ใหม่ทุก 7 วัน)',
        )}
      </div>
    </form>
  );
}

export function GoogleBody({ account, on }: { account: string | null; on: boolean }) {
  const q = useCalendar();
  const [editClient, setEditClient] = useState(false);
  const s = q.data;
  if (q.isLoading) return <Spinner />;

  if (on)
    return (
      <div className="acct">
        <div className="av" style={{ background: '#4285f4' }}>
          G
        </div>
        <div>
          <b>{s?.account ?? account ?? 'Google'}</b>
          <div className="hint">
            {t(
              'Read-only calendar access (calendar.readonly)',
              'อ่านปฏิทินอย่างเดียว (calendar.readonly)',
            )}
          </div>
        </div>
        <span className="ok">✓</span>
      </div>
    );

  if (!s?.hasClient || editClient) return <ClientForm onDone={() => setEditClient(false)} />;

  const start = () =>
    void api.calendar
      .startAuth()
      .then(({ authUrl }) => {
        // The consent screen opens in the browser; the loopback listener finishes the sign-in.
        window.open(authUrl, '_blank', 'noopener,noreferrer');
        void queryClient.invalidateQueries({ queryKey: calKey });
      })
      .catch((e) => toast(errMsg(e), 'bad', 5000));

  return (
    <>
      {s.signingIn ? (
        <>
          <div className="row" style={{ gap: 8, justifyContent: 'center' }}>
            <Spinner />
            <span>{t('Waiting for approval in the browser…', 'รอการอนุญาตในเบราว์เซอร์…')}</span>
          </div>
          <Button
            size="sm"
            variant="ghost"
            style={{ alignSelf: 'center' }}
            onClick={() => void api.calendar.cancelAuth()}
          >
            {t('Cancel', 'ยกเลิก')}
          </Button>
        </>
      ) : (
        <button className="signin" onClick={start}>
          <Icon name="cal" />
          Sign in with Google
        </button>
      )}
      {s.error && (
        <div className="status-bad" style={{ fontSize: 'var(--fs-sm)' }}>
          {s.error}
        </div>
      )}
      <div className="hint" style={{ textAlign: 'center' }}>
        {t(
          'Opens the browser to pick an account · the app never sees your password · ',
          'จะเปิดเบราว์เซอร์ให้เลือกบัญชี · แอปไม่เห็นรหัสผ่านของคุณ · ',
        )}
        <button className="link-btn" onClick={() => setEditClient(true)}>
          {t('Change OAuth client', 'เปลี่ยน OAuth client')}
        </button>
      </div>
    </>
  );
}
