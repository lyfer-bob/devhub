import type { ReactNode } from 'react';
import { useMutation, useQuery } from '@tanstack/react-query';
import { getLang, t, type DailyReport, type SprintSummary } from '@devhub/shared';
import { Button, Spinner } from '@devhub/ui';
import { api } from '../../lib/api';
import { queryClient } from '../../lib/query';
import { toast } from '../../stores/toast';
import { errMsg } from '../claude/util';

const dayText = (date: string) =>
  new Date(`${date}T00:00:00`).toLocaleDateString(
    getLang() === 'th' ? 'th-TH-u-ca-gregory' : 'en-GB',
    { weekday: 'long', day: 'numeric', month: 'long' },
  );

const offText = (date: string) => {
  const day = dayText(date);
  return t(`Off · would go out on ${day}`, `ปิดอยู่ · ถ้าเปิดจะส่ง${day}`);
};
const noDay = () => t('No working day left to send it on', 'ไม่มีวันทำงานเหลือให้ส่ง');

export function nextSummary(s: SprintSummary): string {
  if (s.problem) return s.problem;
  if (!s.next) return noDay();
  if (!s.on) return offText(s.next.date);
  const day = dayText(s.next.date);
  return t(
    `Next: Sprint ${s.next.sprint}, ${day} at ${s.time}`,
    `ครั้งถัดไป: Sprint ${s.next.sprint} ${day} เวลา ${s.time}`,
  );
}

export function nextDaily(s: DailyReport): string {
  if (s.problem) return s.problem;
  if (!s.next) return noDay();
  if (!s.on) return offText(s.next);
  const day = dayText(s.next);
  return t(`Next: ${day} at ${s.time}`, `ครั้งถัดไป: ${day} เวลา ${s.time}`);
}

const sent = () => toast(t('Sent to Telegram', 'ส่งเข้า Telegram แล้ว'), 'ok');
const failed = (e: unknown) => toast(errMsg(e), 'bad');

/** A time of day, saved when the field is left. `false` from `onChange`: not a time to save. */
function TimeInput(p: { label: string; value: string; onChange: (v: string) => void | false }) {
  return (
    <input
      key={p.value}
      className="input tg-time"
      type="time"
      aria-label={p.label}
      defaultValue={p.value}
      onBlur={(e) => {
        const v = e.target.value;
        if (!v || (v !== p.value && p.onChange(v) === false)) e.target.value = p.value;
      }}
    />
  );
}

/** A message the bot sends by itself: switch, time, "Send now", and when the next one goes out. */
function ScheduleCard(p: {
  testId: string;
  title: string;
  sub: string;
  label: string;
  hint: string;
  error: unknown;
  data: { on: boolean; time: string } | undefined;
  next: string;
  paired: boolean;
  saving: boolean;
  sending: boolean;
  onSave: (v: { on: boolean; time: string }) => void;
  onSend: () => void;
  children?: ReactNode;
  more?: ReactNode;
}) {
  const s = p.data;
  return (
    <div className="card" data-testid={p.testId}>
      <div className="card-h">
        {p.title}
        <span className="sub">{p.sub}</span>
      </div>
      <div className="card-b" style={{ display: 'grid', gap: 10 }}>
        {!s ? (
          p.error ? (
            <div className="hint">{errMsg(p.error)}</div>
          ) : (
            <Spinner />
          )
        ) : (
          <>
            <div className="row">
              <label className="row">
                <input
                  type="checkbox"
                  checked={s.on}
                  disabled={p.saving}
                  onChange={(e) => p.onSave({ on: e.target.checked, time: s.time })}
                />
                {p.label}
              </label>
              <TimeInput
                label={t('Time', 'เวลา')}
                value={s.time}
                onChange={(time) => p.onSave({ on: s.on, time })}
              />
              {p.children}
              <Button
                size="sm"
                style={{ marginLeft: 'auto' }}
                disabled={!p.paired || p.sending}
                onClick={p.onSend}
              >
                {p.sending && <Spinner />}
                {t('Send now', 'ส่งเลย')}
              </Button>
            </div>
            {p.more}
            <div className="hint" data-testid={`${p.testId}-next`}>
              {p.next}
            </div>
            <div className="hint">{p.hint}</div>
          </>
        )}
      </div>
    </div>
  );
}

const DAILY = ['telegram', 'daily'] as const;

/** What the user did today, in plain words, after each working day. */
export function DailyReportCard({ paired }: { paired: boolean }) {
  const q = useQuery({ queryKey: DAILY, queryFn: api.telegram.daily, staleTime: 60_000 });
  const save = useMutation({
    mutationFn: api.telegram.setDaily,
    onSuccess: (s) => queryClient.setQueryData(DAILY, s),
    onError: failed,
  });
  const send = useMutation({
    mutationFn: api.telegram.sendDaily,
    onSuccess: sent,
    onError: failed,
  });
  const s = q.data;
  const put = (v: Partial<DailyReport>) => {
    if (!s) return false;
    const { on, time, from, to, lang } = { ...s, ...v };
    if (from >= to) {
      toast(t('Work must start before it ends', 'เวลาเริ่มงานต้องมาก่อนเวลาเลิกงาน'), 'bad');
      return false;
    }
    save.mutate({ on, time, from, to, lang });
  };
  return (
    <ScheduleCard
      testId="tg-daily"
      title={t('Daily report', 'สรุปงานประจำวัน')}
      sub={t(
        'Your tasks of the day: what was done, the problem and the fix',
        'task ของคุณในวันนั้น: ทำอะไร เจอปัญหาอะไร แก้อย่างไร',
      )}
      label={t('Send every working day at', 'ส่งทุกวันทำงาน เวลา')}
      hint={t(
        'Claude sums up the Notion notes and your commits in plain words (about a minute). It cannot open files or run anything. Holidays and your leave are skipped.',
        'Claude สรุปบันทึกใน Notion และ commit ของคุณเป็นภาษาง่ายๆ (ราว 1 นาที) โดยเปิดไฟล์หรือรันคำสั่งไม่ได้ ข้ามวันหยุดและวันลาของคุณ',
      )}
      error={q.error}
      data={s}
      next={s ? nextDaily(s) : ''}
      paired={paired}
      saving={save.isPending}
      sending={send.isPending}
      onSave={(v) => void put(v)}
      onSend={() => send.mutate()}
      more={
        s && (
          <>
            <div className="row">
              {t('Work hours', 'เวลาทำงาน')}
              <TimeInput
                label={t('Work starts at', 'เริ่มงาน')}
                value={s.from}
                onChange={(from) => put({ from })}
              />
              –
              <TimeInput
                label={t('Work ends at', 'เลิกงาน')}
                value={s.to}
                onChange={(to) => put({ to })}
              />
            </div>
            <div className="hint">
              {s.time < s.to
                ? t(
                    'It goes out before work ends, so what you do after that is not reported.',
                    'เวลาส่งอยู่ก่อนเลิกงาน งานที่ทำหลังส่งจะไม่อยู่ในสรุป',
                  )
                : t(
                    'Only tasks you wrote code for in these hours are reported. Overtime that names a task is added: what you do after the report goes out comes with the next one.',
                    'สรุปเฉพาะ task ที่เขียนโค้ดในช่วงนี้ ส่วน OT ที่ระบุ task จะรวมให้ด้วย ถ้าทำหลังส่งสรุปไปแล้วจะอยู่ในสรุปครั้งถัดไป',
                  )}
            </div>
          </>
        )
      }
    >
      <select
        className="input tg-lang"
        aria-label={t('Language of the report', 'ภาษาของสรุป')}
        value={s?.lang ?? 'en'}
        disabled={save.isPending}
        onChange={(e) => void put({ lang: e.target.value as DailyReport['lang'] })}
      >
        <option value="th">ไทย</option>
        <option value="en">English</option>
      </select>
    </ScheduleCard>
  );
}

const SUMMARY = ['telegram', 'summary'] as const;

/** The user's own points, sent to the paired phone on the last working day of each sprint. */
export function SprintSummaryCard({ paired }: { paired: boolean }) {
  const q = useQuery({ queryKey: SUMMARY, queryFn: api.telegram.summary, staleTime: 60_000 });
  const save = useMutation({
    mutationFn: api.telegram.setSummary,
    onSuccess: (s) => queryClient.setQueryData(SUMMARY, s),
    onError: failed,
  });
  const send = useMutation({
    mutationFn: api.telegram.sendSummary,
    onSuccess: sent,
    onError: failed,
  });
  return (
    <ScheduleCard
      testId="tg-summary"
      title={t('Sprint points summary', 'สรุป point ของ sprint')}
      sub={t(
        'Only your own points, ready to forward to your lead',
        'เฉพาะ point ของคุณ พร้อมส่งต่อให้หัวหน้า',
      )}
      label={t('Send on the last working day of the sprint, at', 'ส่งวันทำงานสุดท้ายของ sprint เวลา')}
      hint={t(
        'Holidays and your leave are skipped. If the computer is off at that time, it goes out as soon as DevHub runs again.',
        'ข้ามวันหยุดและวันลาของคุณ ถ้าตอนนั้นเครื่องปิดอยู่ จะส่งทันทีที่ DevHub เปิดอีกครั้ง',
      )}
      error={q.error}
      data={q.data}
      next={q.data ? nextSummary(q.data) : ''}
      paired={paired}
      saving={save.isPending}
      sending={send.isPending}
      onSave={(v) => save.mutate(v)}
      onSend={() => send.mutate()}
    />
  );
}
