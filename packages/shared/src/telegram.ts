import { z } from 'zod';
import { t } from './i18n.ts';

// Telegram bot: pure helpers used by the UI (the bot itself runs in the Rust core).

type TgCommand = { cmd: string; args?: string; desc: string };
/** A command whose args/description follow the UI language (getters, read at render time). */
const cmd = (c: string, desc: [string, string], args?: [string, string]): TgCommand => {
  const out: TgCommand = {
    cmd: c,
    get desc() {
      return t(desc[0], desc[1]);
    },
  };
  if (args)
    Object.defineProperty(out, 'args', { enumerable: true, get: () => t(args[0], args[1]) });
  return out;
};

export const TG_COMMANDS: TgCommand[] = [
  cmd('/today', ["Today's meetings + tasks in progress", 'ประชุมวันนี้ + task ที่กำลังทำ']),
  cmd('/tasks', ['Tasks in progress', 'task ที่กำลังทำ']),
  cmd(
    '/task',
    ['Change a task status in Notion', 'เปลี่ยนสถานะ task ใน Notion'],
    ['<ID> <status>', '<ID> <สถานะ>'],
  ),
  cmd('/hours', ["This month's man-hours + sprint points", 'man-hour เดือนนี้ + point ของ sprint']),
  cmd(
    '/git',
    ['Current branch, latest commit, ahead/behind', 'branch ปัจจุบัน, commit ล่าสุด, ahead/behind'],
    ['<repo>', '<repo>'],
  ),
  cmd(
    '/claude',
    ['Run Claude Code with Allow / Deny buttons', 'สั่ง Claude Code พร้อมปุ่ม Allow / Deny'],
    ['<project> <prompt>', '<project> <คำสั่ง>'],
  ),
  cmd('/sessions', ['Latest Claude sessions', 'Claude session ล่าสุด']),
  cmd(
    '/resume',
    ['Continue an earlier session', 'ทำ session เดิมต่อ'],
    ['<id> <prompt>', '<id> <คำสั่ง>'],
  ),
  cmd(
    '/mode',
    ['Change the permission mode (needs confirmation)', 'เปลี่ยน permission mode (ต้องยืนยัน)'],
    ['<default|acceptEdits|plan>', '<default|acceptEdits|plan>'],
  ),
  cmd('/stop', ['Stop the Claude run started from Telegram', 'หยุด Claude ที่สั่งจาก Telegram']),
  cmd('/help', ['All commands', 'คำสั่งทั้งหมด']),
];

export const TgLogEntry = z.object({
  id: z.number(),
  at: z.string(),
  /** Masked Telegram user id. */
  user: z.string(),
  command: z.string(),
  result: z.enum(['ok', 'error', 'ignored', 'denied', 'pending']),
  detail: z.string(),
});
export type TgLogEntry = z.infer<typeof TgLogEntry>;

export const TelegramState = z.object({
  hasToken: z.boolean(),
  /** Kill switch: false = the bot does not poll and answers nothing. */
  enabled: z.boolean(),
  bot: z.string().nullable(),
  paired: z.object({ name: z.string(), user: z.string() }).nullable(),
  /** Only while pairing; shown in the app, never sent by the bot. */
  pairing: z.object({ code: z.string(), expiresAt: z.string() }).nullable(),
  polling: z.enum(['off', 'starting', 'polling', 'error']),
  error: z.string().nullable(),
  log: z.array(TgLogEntry),
});
export type TelegramState = z.infer<typeof TelegramState>;

/** The sprint summary the bot sends on the last working day of a sprint. */
export const SprintSummary = z.object({
  on: z.boolean(),
  /** Local time, "HH:MM". */
  time: z.string(),
  /** The next one, whether it is on or not; null when no working day is left. */
  next: z.object({ sprint: z.number(), date: z.string() }).nullable(),
  /** Why the user's points cannot be worked out. */
  problem: z.string().nullable(),
});
export type SprintSummary = z.infer<typeof SprintSummary>;

/** The daily report the bot sends after each working day. */
export const DailyReport = z.object({
  on: z.boolean(),
  time: z.string(),
  /** Work hours: what was done outside them is reported only as overtime. */
  from: z.string(),
  to: z.string(),
  /** Language of the report. */
  lang: z.enum(['en', 'th']),
  /** The next day it goes out, whether it is on or not. */
  next: z.string().nullable(),
  problem: z.string().nullable(),
});
export type DailyReport = z.infer<typeof DailyReport>;
