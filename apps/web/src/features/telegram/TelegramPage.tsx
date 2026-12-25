import { useMutation } from '@tanstack/react-query';
import { TG_COMMANDS, t, type TelegramState, type TgLogEntry } from '@devhub/shared';
import { Button, EmptyState, Icon, Spinner, Tag, type TagTone } from '@devhub/ui';
import { api } from '../../lib/api';
import { ToConnections } from '../../pages/ToConnections';
import { toast } from '../../stores/toast';
import { errMsg } from '../claude/util';
import { PairingCode } from './PairingCode';
import { DailyReportCard, SprintSummaryCard } from './ReportCards';
import { setTelegramState, useTelegram } from './queries';
import './telegram.css';

const RESULT_TONE: Record<TgLogEntry['result'], TagTone> = {
  ok: 'green',
  pending: 'accent',
  error: 'red',
  denied: 'yellow',
  ignored: 'default',
};

const resultLabel = (r: TgLogEntry['result']): string =>
  ({
    ok: t('Done', 'สำเร็จ'),
    pending: t('Awaiting approval', 'รอยืนยัน'),
    error: t('Error', 'ผิดพลาด'),
    denied: t('Denied', 'ปฏิเสธ'),
    ignored: t('Ignored', 'ไม่ตอบ'),
  })[r];

const hhmm = (iso: string) => {
  const d = new Date(iso);
  const today = new Date().toDateString() === d.toDateString();
  const time = `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;
  return today ? time : `${d.getDate()}/${d.getMonth() + 1} ${time}`;
};

function StatusTag({ s }: { s: TelegramState }) {
  if (!s.enabled) return <Tag tone="red">● {t('Off (kill switch)', 'ปิดอยู่ (kill switch)')}</Tag>;
  if (s.polling === 'polling')
    return <Tag tone="green">● {t('Online · long polling', 'ออนไลน์ · long polling')}</Tag>;
  if (s.polling === 'starting') return <Tag tone="yellow">● {t('Connecting…', 'กำลังเชื่อม…')}</Tag>;
  if (s.polling === 'error') return <Tag tone="red">● {t("Can't connect", 'เชื่อมไม่ได้')}</Tag>;
  return <Tag>● {t('Offline', 'ออฟไลน์')}</Tag>;
}

function ConnectionCard({ s }: { s: TelegramState }) {
  const enable = useMutation({
    mutationFn: api.telegram.setEnabled,
    onSuccess: (st) => {
      setTelegramState(st);
      toast(
        st.enabled
          ? t('Bot turned on', 'เปิด bot แล้ว')
          : t(
              'Bot turned off. Commands from the phone will be ignored',
              'ปิด bot แล้ว ทุกคำสั่งจากมือถือจะไม่ถูกรับ',
            ),
      );
    },
    onError: (e) => toast(errMsg(e), 'bad'),
  });
  const unpair = useMutation({
    mutationFn: api.telegram.unpair,
    onSuccess: (st) => {
      setTelegramState(st);
      toast(
        t(
          'Unpaired. Send a new code from Telegram to pair again',
          'ยกเลิกการจับคู่แล้ว ส่งรหัสใหม่จาก Telegram เพื่อจับคู่อีกครั้ง',
        ),
      );
    },
    onError: (e) => toast(errMsg(e), 'bad'),
  });
  return (
    <div className="card" data-testid="tg-connection">
      <div className="card-h">
        {t('Connection', 'การเชื่อมต่อ')}
        <span style={{ marginLeft: 'auto' }}>
          <StatusTag s={s} />
        </span>
      </div>
      <div className="card-b" style={{ display: 'grid', gap: 12 }}>
        <div className="grid g2" style={{ gap: 12 }}>
          <div>
            <label className="label">Bot</label>
            <div className="input mono">{s.bot ?? '—'}</div>
          </div>
          <div>
            <label className="label">Bot token</label>
            <div className="input mono">
              ••••••••••:••••••{' '}
              <span className="muted">{t('(stored in the Keychain)', '(เก็บใน Keychain)')}</span>
            </div>
          </div>
        </div>
        {s.error && s.enabled && <div className="hint tg-err">{s.error}</div>}
        {s.paired ? (
          <div className="grid g2" style={{ gap: 12 }}>
            <div>
              <label className="label">{t('Allowed Telegram user', 'Telegram user ที่อนุญาต')}</label>
              <div className="input" data-testid="tg-paired">
                {s.paired.name} (ID {s.paired.user})
              </div>
            </div>
            <div style={{ display: 'flex', alignItems: 'flex-end' }}>
              <Button size="sm" onClick={() => unpair.mutate()} disabled={unpair.isPending}>
                {t('Unpair', 'ยกเลิกการจับคู่')}
              </Button>
            </div>
          </div>
        ) : s.enabled ? (
          <PairingCode />
        ) : null}
        <div className="row">
          {s.enabled ? (
            <Button
              variant="red"
              size="sm"
              onClick={() => enable.mutate(false)}
              disabled={enable.isPending}
            >
              {t('Turn the bot off now', 'ปิด bot ทันที')}
            </Button>
          ) : (
            <Button
              variant="primary"
              size="sm"
              onClick={() => enable.mutate(true)}
              disabled={enable.isPending}
            >
              {t('Turn the bot on', 'เปิด bot')}
            </Button>
          )}
          <span className="muted">
            {t(
              'Messages from other users are dropped without a reply',
              'ข้อความจาก user อื่นจะถูกทิ้งและไม่ตอบ',
            )}
          </span>
        </div>
      </div>
    </div>
  );
}

function Commands() {
  return (
    <div className="card">
      <div className="card-h">
        {t('Commands', 'คำสั่งที่ใช้ได้')}
        <span className="sub">
          {t(
            'Choose a session once with /sessions, then just type to Claude',
            'เลือก session ครั้งเดียวด้วย /sessions แล้วพิมพ์คุยกับ Claude ได้เลย',
          )}
        </span>
      </div>
      <table className="t">
        <tbody>
          {TG_COMMANDS.map((c) => (
            <tr key={c.cmd}>
              <td className="mono">
                {c.cmd}
                {c.args ? ` ${c.args}` : ''}
              </td>
              <td>{c.desc}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function Log({ log }: { log: TgLogEntry[] }) {
  return (
    <div className="card" data-testid="tg-log">
      <div className="card-h">
        {t('Command log', 'Log คำสั่งล่าสุด')}
        <span className="sub">
          {t(
            'Every command the bot received, including from other users',
            'ทุกคำสั่งที่ bot ได้รับ รวมจาก user อื่น',
          )}
        </span>
      </div>
      {log.length === 0 ? (
        <div className="card-b muted">{t('No commands yet', 'ยังไม่มีคำสั่ง')}</div>
      ) : (
        <div className="tg-log">
          {log.map((l) => (
            <div className="task-row" key={l.id} title={l.detail}>
              <span className="muted num">{hhmm(l.at)}</span>
              <span className="ttl">
                <span className="mono">{l.command}</span>
                {l.detail && <span className="muted"> · {l.detail}</span>}
              </span>
              {l.user && <span className="muted mono">{l.user}</span>}
              <Tag tone={RESULT_TONE[l.result]}>{resultLabel(l.result)}</Tag>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

/** Phone-style view of the recent conversation, built from the command log. */
function Phone({ s }: { s: TelegramState }) {
  const rows = s.log
    .filter((l) => l.result !== 'ignored')
    .slice(0, 12)
    .reverse();
  return (
    <div className="phone" aria-label={t('Recent chat preview', 'ตัวอย่างแชตล่าสุด')}>
      <div className="tg-h">
        <div className="av">D</div>
        <div>
          <b>{s.bot ?? 'DevHub Bot'}</b>
          <div style={{ fontSize: 'var(--fs-xs)', color: '#7f91a4' }}>
            {s.enabled && s.polling === 'polling'
              ? t('bot · online', 'bot · ออนไลน์')
              : t('bot · offline', 'bot · ออฟไลน์')}
          </div>
        </div>
      </div>
      <div className="tg-body">
        {rows.length === 0 && (
          <div className="tg-m tg-bot">
            {s.paired
              ? t(
                  'Type /sessions in Telegram to get started',
                  'พิมพ์ /sessions ใน Telegram เพื่อเริ่มใช้งาน',
                )
              : t('Send the pairing code to the bot to get started', 'ส่งรหัสจับคู่ให้ bot เพื่อเริ่มใช้งาน')}
          </div>
        )}
        {rows.map((l) => (
          <div key={l.id} style={{ display: 'contents' }}>
            <div className="tg-m tg-me">{l.command}</div>
            {l.detail && <div className="tg-m tg-bot">{l.detail}</div>}
          </div>
        ))}
      </div>
      <div className="tg-in">
        <input
          placeholder={t(
            'Type commands in the Telegram app on your phone',
            'พิมพ์คำสั่งในแอป Telegram บนมือถือ',
          )}
          disabled
          aria-label={t('Message', 'ข้อความ')}
        />
      </div>
    </div>
  );
}

export default function TelegramPage() {
  const { data: s, isLoading } = useTelegram();
  if (isLoading || !s)
    return (
      <div className="page" data-testid="page-telegram">
        <Spinner />
      </div>
    );
  if (!s.hasToken)
    return (
      <div className="page" data-testid="page-telegram">
        <EmptyState
          icon={<Icon name="tg" size={22} />}
          title={t('No Telegram bot connected yet', 'ยังไม่ได้เชื่อม Telegram bot')}
        >
          <div className="muted">
            {t(
              'Create a bot with @BotFather, paste its token on the Connections page, then send the bot the 6-digit pairing code',
              'สร้าง bot กับ @BotFather แล้ววาง token ในหน้า Connections จากนั้นส่งรหัสจับคู่ 6 หลักให้ bot',
            )}
          </div>
          <ToConnections />
        </EmptyState>
        <div style={{ marginTop: 14 }}>
          <Commands />
        </div>
      </div>
    );
  return (
    <div className="page tg-page" data-testid="page-telegram">
      <div className="tg-grid">
        <div style={{ display: 'flex', flexDirection: 'column', gap: 14, minWidth: 0 }}>
          <ConnectionCard s={s} />
          <DailyReportCard paired={!!s.paired && s.enabled} />
          <SprintSummaryCard paired={!!s.paired && s.enabled} />
          <Commands />
          <Log log={s.log} />
        </div>
        <Phone s={s} />
      </div>
    </div>
  );
}
