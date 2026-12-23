import { useState, type FormEvent, type ReactNode } from 'react';
import { Button, Icon, PasswordField, Segmented, Spinner, StatusPill } from '@devhub/ui';
import { isConnected, t, type ConnectionStatus } from '@devhub/shared';
import { connMeta } from './meta';
import { useConnectionActions } from './useConnectionActions';
import { queryClient, qk } from '../../lib/query';
import { toast } from '../../stores/toast';
import { GoogleBody } from './GoogleBody';
import { GitHubBody } from '../github/GitHubBody';
import { ClaudeUpdate } from './ClaudeUpdate';
import { PairingCode } from '../telegram/PairingCode';

function TokenForm({
  id,
  placeholder,
  submitLabel,
  hint,
}: {
  id: 'notion' | 'telegram' | 'claude';
  placeholder: string;
  submitLabel: string;
  hint: ReactNode;
}) {
  const [value, setValue] = useState('');
  const { saveToken } = useConnectionActions();
  const submit = (e: FormEvent) => {
    e.preventDefault();
    const token = value.trim();
    if (!token) return void toast(t('Paste a token first', 'วาง token ก่อน'), 'warn');
    saveToken.mutate({ id, token }, { onSuccess: () => setValue('') });
  };
  return (
    <form onSubmit={submit} className="conn-b" style={{ padding: 0 }}>
      <PasswordField
        aria-label={`${connMeta()[id].name} token`}
        placeholder={placeholder}
        value={value}
        onChange={(e) => setValue(e.target.value)}
      />
      <Button
        type="submit"
        variant="primary"
        style={{ justifyContent: 'center' }}
        disabled={saveToken.isPending}
      >
        {saveToken.isPending ? t('Saving…', 'กำลังบันทึก…') : submitLabel}
      </Button>
      <div className="hint">{hint}</div>
    </form>
  );
}

function Account({
  avatar,
  color,
  title,
  sub,
}: {
  avatar: string;
  color: string;
  title: ReactNode;
  sub: ReactNode;
}) {
  return (
    <div className="acct">
      <div className="av" style={{ background: color }}>
        {avatar}
      </div>
      <div>
        <b>{title}</b>
        <div className="hint">{sub}</div>
      </div>
      <span className="ok">✓</span>
    </div>
  );
}

function Body({ c }: { c: ConnectionStatus }) {
  const { setClaudeMode } = useConnectionActions();
  switch (c.id) {
    case 'notion':
      if (c.state === 'on')
        return (
          <>
            <Account
              avatar="N"
              color="#4b5563"
              title="Notion"
              sub={`integration ${c.account ?? ''}`}
            />
            <div className="hint">
              {c.verified ? t('Token verified · ', 'ตรวจ token แล้ว · ') : ''}
              {t(
                'Pick the databases (Tasks, Projects, Leave, OT) on the Tasks page',
                'เลือก database (Tasks, Projects, วันลา, OT) ได้ในหน้า Tasks',
              )}
            </div>
          </>
        );
      return (
        <TokenForm
          id="notion"
          placeholder={t('ntn_… or secret_…', 'ntn_… หรือ secret_…')}
          submitLabel={t('Connect Notion', 'เชื่อมต่อ Notion')}
          hint={t(
            'Create an internal integration at notion.so/my-integrations, then share your databases with it',
            'สร้าง internal integration ที่ notion.so/my-integrations แล้ว share database ให้ integration นั้น',
          )}
        />
      );
    case 'google':
      return <GoogleBody on={c.state === 'on'} account={c.account} />;
    case 'github':
      return <GitHubBody on={c.state === 'on'} account={c.account} />;
    case 'claude': {
      const mode = c.claudeMode ?? 'local';
      const seg = (
        <div style={{ alignSelf: 'flex-start' }}>
          <Segmented
            label={t('How to use Claude', 'วิธีใช้ Claude')}
            value={mode}
            onChange={(m) => setClaudeMode.mutate(m)}
            options={[
              { value: 'local', label: t('Local Claude Code', 'Claude Code ในเครื่อง') },
              { value: 'api', label: 'API key' },
            ]}
          />
        </div>
      );
      if (mode === 'local')
        return (
          <>
            {seg}
            {c.claudeLocal ? (
              <Account
                avatar="✳"
                color="#d97757"
                title={t('Claude Code found on this machine', 'พบ Claude Code ในเครื่อง')}
                sub={t(
                  'Uses the quota of the plan you are logged in with',
                  'ใช้โควตาจากแพ็กเกจที่ login ไว้',
                )}
              />
            ) : (
              <>
                <div className="hint">
                  {t(
                    'Claude Code was not found on this machine. Install it, then open a terminal and run:',
                    'ยังไม่พบ Claude Code ในเครื่องนี้ ติดตั้งแล้วเปิด terminal พิมพ์:',
                  )}
                </div>
                <div className="cli">claude → /login</div>
                <Button
                  size="sm"
                  style={{ alignSelf: 'flex-start' }}
                  onClick={() => void queryClient.invalidateQueries({ queryKey: qk.connections })}
                >
                  {t('Check again', 'ตรวจอีกครั้ง')}
                </Button>
              </>
            )}
            {c.claudeLocal && <ClaudeUpdate />}
          </>
        );
      return (
        <>
          {seg}
          {c.state === 'on' ? (
            <Account
              avatar="✳"
              color="#d97757"
              title={<span className="mono">sk-ant-{c.account?.replace('token ', '')}</span>}
              sub={t(
                'Billed per use through the Claude Console',
                'คิดเงินตามการใช้งานจริงผ่าน Claude Console',
              )}
            />
          ) : (
            <TokenForm
              id="claude"
              placeholder="sk-ant-…"
              submitLabel={t('Save API key', 'บันทึก API key')}
              hint={t(
                'Create a key in the Claude Console · kept only in the keychain',
                'สร้าง key ได้ที่ Claude Console · เก็บใน Keychain เท่านั้น',
              )}
            />
          )}
          {c.claudeLocal && <ClaudeUpdate />}
        </>
      );
    }
    case 'telegram':
      if (c.state === 'pending')
        return (
          <>
            <Account
              avatar="B"
              color="#38bdf8"
              title={t('Bot token saved', 'บันทึก bot token แล้ว')}
              sub={c.account ?? ''}
            />
            <PairingCode />
          </>
        );
      if (c.state === 'on')
        return <Account avatar="B" color="#38bdf8" title="Telegram bot" sub={c.account ?? ''} />;
      return (
        <TokenForm
          id="telegram"
          placeholder="123456789:AA…"
          submitLabel={t('Connect bot', 'เชื่อมต่อ bot')}
          hint={t(
            'Create a bot and get its token from @BotFather',
            'สร้าง bot และรับ token จาก @BotFather',
          )}
        />
      );
  }
}

export function ConnectionCard({ c }: { c: ConnectionStatus }) {
  const m = connMeta()[c.id];
  const { disconnect, test } = useConnectionActions();
  const on = isConnected(c);
  const pill = on ? 'on' : c.state === 'pending' ? 'pending' : 'off';
  const canDisconnect = c.state !== 'off' && (c.id !== 'claude' || c.claudeMode === 'api');
  return (
    <div className={`conn${on ? ' is-on' : ''}`} data-testid={`conn-${c.id}`} data-state={pill}>
      <div className="conn-h">
        <div className="conn-ic" style={{ ['--c' as string]: m.color }}>
          <Icon name={m.icon} />
        </div>
        <div>
          <b>{m.name}</b>
          <div className="hint">{m.desc}</div>
        </div>
        <StatusPill state={pill} />
      </div>
      <div className="conn-b">
        <Body c={c} />
      </div>
      <div className="conn-f">
        {m.how}
        <span style={{ marginLeft: 'auto' }} />
        {on && (
          <Button size="sm" onClick={() => test.mutate(c.id)} disabled={test.isPending}>
            {test.isPending && <Spinner />}
            {t('Test', 'ทดสอบ')}
          </Button>
        )}
        {canDisconnect && (
          <Button variant="ghost" size="sm" onClick={() => disconnect.mutate(c.id)}>
            {t('Disconnect', 'ยกเลิกการเชื่อมต่อ')}
          </Button>
        )}
      </div>
    </div>
  );
}
