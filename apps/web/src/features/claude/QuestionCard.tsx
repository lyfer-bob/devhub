import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import { t, type Approval, type Question } from '@devhub/shared';
import { Button } from '@devhub/ui';
import { api } from '../../lib/api';
import { toast } from '../../stores/toast';
import { errMsg } from './util';

const KEYS = 'ABCDEFG';

/** Per question: the picked option values, or the user's own words. */
type Pick = { values: string[]; own: string | null };

/** The text sent back for one question ("a, b" for several picks). */
export function answerText(p: Pick | undefined): string {
  if (!p) return '';
  if (p.own !== null) return p.own.trim();
  return p.values.join(', ');
}

/** Where the highlight starts: Claude's recommended option, else the first. */
export function startIndex(q: Question): number {
  return Math.max(
    0,
    q.options.findIndex((o) => o.recommended),
  );
}

/** The user is in the middle of writing something (an empty composer doesn't count). */
function typingElsewhere() {
  const a = document.activeElement as HTMLElement | null;
  if (!a) return false;
  if (a instanceof HTMLTextAreaElement || a instanceof HTMLInputElement)
    return a.value.trim() !== '';
  return a.isContentEditable && (a.textContent ?? '').trim() !== '';
}

/**
 * Claude's multiple-choice question (AskUserQuestion), as in Claude Code: pick an option with a
 * click, a letter or ↑↓ + Enter; Claude's pick is marked "Recommended" and highlighted first; "Other"
 * takes your own words. One single-choice question is sent on pick; several need "Send answer".
 */
export function QuestionCard({ runId, approval }: { runId: string; approval: Approval }) {
  const questions = approval.questions ?? [];
  const oneTap = questions.length === 1 && !questions[0]!.multiSelect;
  const [picks, setPicks] = useState<Record<string, Pick>>({});
  const [busy, setBusy] = useState(false);
  const firstRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    // Take the keyboard unless the user is typing somewhere (e.g. the composer).
    if (!typingElsewhere()) firstRef.current?.focus();
  }, []);

  const send = async (all: Record<string, Pick>) => {
    const answers: Record<string, string> = {};
    for (const q of questions) answers[q.question] = answerText(all[q.question]);
    setBusy(true);
    try {
      await api.claude.answer(runId, approval.id, answers);
    } catch (e) {
      toast(errMsg(e), 'bad');
      setBusy(false);
    }
  };
  const skip = async () => {
    setBusy(true);
    try {
      await api.claude.decide(runId, approval.id, 'deny');
    } catch (e) {
      toast(errMsg(e), 'bad');
      setBusy(false);
    }
  };
  const set = (q: Question, p: Pick) => {
    const next = { ...picks, [q.question]: p };
    setPicks(next);
    if (oneTap && (p.own === null || p.own.trim())) void send(next);
  };
  const ready = questions.every((q) => answerText(picks[q.question]).length > 0);

  return (
    <div
      className="approve question"
      data-testid="question"
      role="group"
      aria-label={t('Question from Claude', 'คำถามจาก Claude')}
    >
      <div className="approve-h">❓ {approval.title}</div>
      {questions.map((q, i) => (
        <QuestionBlock
          key={q.question}
          q={q}
          pick={picks[q.question]}
          busy={busy}
          focusRef={i === 0 ? firstRef : undefined}
          oneTap={oneTap}
          onPick={(p) => set(q, p)}
        />
      ))}
      <div className="approve-f">
        {!oneTap && (
          <Button
            size="sm"
            variant="green"
            disabled={busy || !ready}
            onClick={() => void send(picks)}
          >
            {t('Send answer', 'ส่งคำตอบ')}
          </Button>
        )}
        <span className="hint">
          {oneTap
            ? t(
                `Press A–${KEYS[questions[0]!.options.length - 1]} or ↑↓ then Enter`,
                `กด A–${KEYS[questions[0]!.options.length - 1]} หรือ ↑↓ แล้ว Enter`,
              )
            : t('Answer every question, then send', 'ตอบครบทุกข้อแล้วกดส่ง')}
        </span>
        <Button
          size="sm"
          style={{ marginLeft: 'auto' }}
          disabled={busy}
          onClick={() => void skip()}
        >
          {t('Skip', 'ข้าม')}
        </Button>
      </div>
    </div>
  );
}

function QuestionBlock({
  q,
  pick,
  busy,
  focusRef,
  oneTap,
  onPick,
}: {
  q: Question;
  pick: Pick | undefined;
  busy: boolean;
  focusRef: React.RefObject<HTMLDivElement | null> | undefined;
  oneTap: boolean;
  onPick: (p: Pick) => void;
}) {
  const [cursor, setCursor] = useState(() => startIndex(q));
  const [own, setOwn] = useState('');
  const ownRef = useRef<HTMLInputElement>(null);
  const count = q.options.length + 1; // + "Other"
  const values = pick?.own === null ? (pick?.values ?? []) : [];

  const choose = (i: number) => {
    if (busy) return;
    if (i === q.options.length) {
      setCursor(i);
      ownRef.current?.focus();
      return;
    }
    const v = q.options[i]!.value;
    setCursor(i);
    if (q.multiSelect) {
      const next = values.includes(v) ? values.filter((x) => x !== v) : [...values, v];
      // Keep Claude's order, not the click order.
      onPick({ values: q.options.map((o) => o.value).filter((x) => next.includes(x)), own: null });
    } else onPick({ values: [v], own: null });
  };

  const onKey = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.target !== e.currentTarget) return;
    const k = e.key.toUpperCase();
    const letter = KEYS.indexOf(k);
    const digit = Number.parseInt(e.key, 10) - 1;
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      setCursor((c) => (c + (e.key === 'ArrowDown' ? 1 : count - 1)) % count);
    } else if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      choose(cursor);
    } else if (!e.metaKey && !e.ctrlKey && !e.altKey && letter >= 0 && letter < count) {
      e.preventDefault();
      choose(letter);
    } else if (!e.metaKey && !e.ctrlKey && digit >= 0 && digit < count) {
      e.preventDefault();
      choose(digit);
    }
  };

  const preview = q.options[cursor]?.preview;
  const ownKey = KEYS[q.options.length];
  return (
    <div className="q-block">
      <div className="q-title">
        {q.header && <span className="q-chip">{q.header}</span>}
        <span>{q.question}</span>
        {q.multiSelect && <span className="hint">{t('Pick any', 'เลือกได้หลายข้อ')}</span>}
      </div>
      <div
        className="q-opts"
        role={q.multiSelect ? 'group' : 'radiogroup'}
        aria-label={q.question}
        tabIndex={0}
        ref={focusRef}
        onKeyDown={onKey}
      >
        {q.options.map((o, i) => {
          const on = values.includes(o.value);
          return (
            <div
              key={o.value}
              role={q.multiSelect ? 'checkbox' : 'radio'}
              aria-checked={on}
              aria-disabled={busy}
              className={`q-opt${i === cursor ? ' cur' : ''}${on ? ' on' : ''}`}
              data-testid="q-opt"
              onMouseEnter={() => setCursor(i)}
              onClick={() => choose(i)}
            >
              <span className="q-key">{q.multiSelect ? (on ? '✓' : KEYS[i]) : KEYS[i]}</span>
              <span className="q-text">
                <span className="q-label">
                  {o.label}
                  {o.recommended && <span className="q-rec">{t('Recommended', 'แนะนำ')}</span>}
                </span>
                {o.description && <span className="q-desc">{o.description}</span>}
              </span>
            </div>
          );
        })}
        <div
          className={`q-opt q-own${cursor === q.options.length ? ' cur' : ''}${pick?.own != null ? ' on' : ''}`}
          onClick={() => choose(q.options.length)}
        >
          <span className="q-key">{ownKey}</span>
          <input
            ref={ownRef}
            className="q-own-input"
            data-testid="q-own"
            placeholder={t(
              'Other — type your own answer, then press Enter',
              'อื่นๆ — พิมพ์คำตอบเอง แล้วกด Enter',
            )}
            value={own}
            disabled={busy}
            maxLength={2000}
            onFocus={() => setCursor(q.options.length)}
            onChange={(e) => {
              setOwn(e.target.value);
              if (!oneTap)
                onPick(
                  e.target.value.trim()
                    ? { values: [], own: e.target.value }
                    : { values: [], own: null },
                );
            }}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && own.trim()) {
                e.preventDefault();
                onPick({ values: [], own });
              } else if (e.key === 'Escape' || (e.key === 'ArrowUp' && !own)) {
                e.preventDefault();
                e.currentTarget.closest<HTMLElement>('.q-opts')?.focus();
                setCursor(q.options.length - 1);
              }
            }}
          />
        </div>
      </div>
      {preview && <pre className="code q-preview">{preview}</pre>}
    </div>
  );
}
