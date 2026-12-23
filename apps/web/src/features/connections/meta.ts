import type { IconName } from '@devhub/ui';
import { t, type ConnectionId } from '@devhub/shared';

/** Card copy from demo.html (CONN_META), in the current language. */
export const connMeta = (): Record<
  ConnectionId,
  { name: string; desc: string; icon: IconName; color: string; how: string }
> => ({
  notion: {
    name: 'Notion',
    desc: t('Tasks, projects, leave and OT', 'Task, Projects, วันลา และ OT'),
    icon: 'tasks',
    color: '#a8b0c2',
    how: 'Internal integration token',
  },
  google: {
    name: 'Google Calendar & Meet',
    desc: t('Meetings and Google Meet links', 'ตารางประชุมและลิงก์ Google Meet'),
    icon: 'cal',
    color: '#4ea1ff',
    how: t('OAuth 2.0 + PKCE in the browser', 'OAuth 2.0 + PKCE ผ่านเบราว์เซอร์'),
  },
  github: {
    name: 'GitHub',
    desc: t('PR and CI status, remote repos', 'สถานะ PR, CI และ repo ระยะไกล'),
    icon: 'git',
    color: '#a99fff',
    how: t('GitHub CLI login · no token stored', 'ใช้ login ของ GitHub CLI · ไม่เก็บ token'),
  },
  claude: {
    name: 'Claude',
    desc: t(
      'Runs Claude Code on the Claude page and in Telegram',
      'รัน Claude Code ในหน้า Claude และ Telegram',
    ),
    icon: 'claude',
    color: '#d97757',
    how: t('Local Claude Code or an API key', 'Claude Code ในเครื่อง หรือ API key'),
  },
  telegram: {
    name: 'Telegram Bot',
    desc: t('Run and approve from your phone', 'สั่งงานและอนุมัติจากมือถือ'),
    icon: 'tg',
    color: '#38bdf8',
    how: 'Bot token + pairing code',
  },
});
