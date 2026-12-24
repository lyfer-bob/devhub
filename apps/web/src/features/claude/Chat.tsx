import {
  lazy,
  memo,
  Suspense,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from 'react';
import {
  CLAUDE_MODES,
  t,
  type Approval,
  type ChatItem,
  type ClaudePermissionMode,
  type ClaudeUsage,
  type RunInfo,
} from '@devhub/shared';
import { Button, Icon, Segmented, Spinner } from '@devhub/ui';
import { api } from '../../lib/api';
import { confirmAction } from '../../stores/confirm';
import { toast } from '../../stores/toast';
import { Markdown } from '../tasks/markdown';
import { addFiles, filesOf } from './attach';
import { AttachedFiles } from './AttachedFiles';
import { findPattern } from './find';
import { around, earlier, later, MAX_ROWS, newest, PAGE_ROWS, type Stretch } from './rows';
import { FindBar, type Outside } from './FindBar';
import { QuestionCard } from './QuestionCard';
import { isFolded, summarize, type ToolItem } from './tools';
import { NO_DRAFT, useClaude, type Draft } from './store';
import { errMsg, questionSummary, toolSummary, usageText } from './util';

const FileDiff = lazy(() => import('../git/diff/FileDiff'));

const MODE_LABEL: Record<ClaudePermissionMode, string> = {
  auto: 'Auto',
  default: 'Default',
  acceptEdits: 'Accept edits',
  plan: 'Plan',
};

function ClaudeWho() {
  return (
    <div className="who">
      <span className="cl-logo">✳</span>Claude
    </div>
  );
}

const STATUS_ICON = { running: '', ok: '✓', error: '✕', denied: '⊘' } as const;

const rowTexts = new WeakMap<ChatItem, string>();
/** The text of a row as it will be on the page, to find in it before it is there. */
function rowText(it: ChatItem): string {
  let s = rowTexts.get(it);
  if (s === undefined) {
    s =
      it.kind === 'tool'
        ? `${it.name}${toolSummary(it.name, it.input)}\n${JSON.stringify(it.input, null, 2)}\n${it.result ?? ''}`
        : it.kind === 'assistant'
          ? it.text.replace(/\[([^\]\n]*)\]\([^)\n]*\)/g, '$1').replace(/[*`]/g, '')
          : it.text;
    rowTexts.set(it, s);
  }
  return s;
}

type History = { runId: string; redo: boolean };

async function undoTool({ runId, redo }: History, toolId: string, summary: string) {
  const ok = await confirmAction(
    redo
      ? {
          title: t('Redo this command?', 'ทำคำสั่งนี้กลับคืน (Redo)?'),
          body: t(
            `${summary}\n\nThe repo goes back to how it was after this command ran (as before Undo)`,
            `${summary}\n\nrepo จะกลับไปเป็นแบบหลังคำสั่งนี้รัน (เหมือนตอนก่อนกด Undo)`,
          ),
          ok: 'Redo',
        }
      : {
          title: t('Undo the repo to before this command?', 'ย้อน repo กลับไปก่อนคำสั่งนี้?'),
          body: t(
            `${summary}\n\nBranch, HEAD and uncommitted files go back to how they were before this command ran. New files not in git are not deleted. You can Redo later if you change your mind`,
            `${summary}\n\nbranch, HEAD และไฟล์ที่ยังไม่ commit จะกลับไปเหมือนก่อนรันคำสั่งนี้ ไฟล์ใหม่ที่ไม่ได้อยู่ใน git จะไม่ถูกลบ กด Redo ทีหลังได้ถ้าเปลี่ยนใจ`,
          ),
          ok: 'Undo',
          danger: true,
        },
  );
  if (!ok) return;
  try {
    await api.claude.undo(runId, toolId, redo);
    toast(redo ? t('Command redone', 'ทำคำสั่งกลับคืนแล้ว') : t('Repo undone', 'ย้อน repo กลับแล้ว'), 'ok');
  } catch (e) {
    toast(errMsg(e), 'bad');
  }
}

function UndoButton({ history, item }: { history: History; item: ToolItem }) {
  return (
    <button
      type="button"
      className="btn ghost sm tool-undo"
      title={
        history.redo
          ? t('Redo this command', 'ทำคำสั่งนี้กลับคืน')
          : t('Undo the repo to before this command', 'ย้อน repo กลับไปก่อนคำสั่งนี้')
      }
      onClick={(e) => {
        e.preventDefault();
        void undoTool(history, item.id, toolSummary(item.name, item.input));
      }}
    >
      {history.redo ? '↷ Redo' : '↶ Undo'}
    </button>
  );
}

const ToolCard = memo(function ToolCard({
  row,
  item,
  history,
  open,
}: {
  /** Its place in the chat. */
  row: number;
  item: Extract<ChatItem, { kind: 'tool' }>;
  /** Set when this call can be undone (or redone) and the run is not busy. */
  history?: History | undefined;
  open?: boolean;
}) {
  const question = item.name === 'AskUserQuestion';
  const summary = question
    ? questionSummary(item.input, item.status === 'ok' ? item.result : undefined)
    : toolSummary(item.name, item.input);
  return (
    <details
      className={`tool tool-${item.status}`}
      data-testid="tool-card"
      data-row={row}
      open={open}
    >
      <summary className="tool-h">
        {item.status === 'running' ? <Spinner /> : STATUS_ICON[item.status]}
        <b>{question ? t('Question', 'คำถาม') : item.name}</b>
        <span className="tool-s mono">{summary}</span>
        {item.status === 'denied' && (
          <span className="tool-tag">
            {question ? t('Skipped', 'ข้าม') : t('Denied', 'ไม่อนุญาต')}
          </span>
        )}
        {history && item.status !== 'running' && <UndoButton history={history} item={item} />}
      </summary>
      <div className="tool-b">
        <pre className="code">{JSON.stringify(item.input, null, 2)}</pre>
        {item.result !== undefined && (
          <pre className={`code${item.status === 'ok' ? '' : ' status-bad'}`}>{item.result}</pre>
        )}
      </div>
    </details>
  );
});

const historyOf = (run: RunInfo | null, id: string): History | undefined =>
  !run || run.state === 'running' || run.state === 'starting'
    ? undefined
    : run.undo?.[id]
      ? { runId: run.id, redo: false }
      : run.redo?.[id]
        ? { runId: run.id, redo: true }
        : undefined;

/** Tool calls in a row, folded into one line: a click shows them, one more click shows each. */
function ToolGroup({ row, items, run }: { row: number; items: ToolItem[]; run: RunInfo | null }) {
  const s = summarize(items);
  // The newest command that can be undone, without opening the list. The dialog names it.
  const last = items.findLast((r) => r.status !== 'running' && historyOf(run, r.id));
  return (
    <details className="tools" data-testid="tool-group" data-row={row}>
      <summary className="tools-h">
        {s.running && <Spinner />}
        {s.text && <span className="tools-t">{s.text}</span>}
        {s.running && (
          <span className="tool-s">
            <b>{s.running.name}</b>{' '}
            <span className="mono">{toolSummary(s.running.name, s.running.input)}</span>
          </span>
        )}
        {s.added > 0 && <span className="up">+{s.added}</span>}
        {s.removed > 0 && <span className="down">−{s.removed}</span>}
        {s.failed > 0 && (
          <span className="status-bad">{t(`${s.failed} failed`, `ไม่สำเร็จ ${s.failed}`)}</span>
        )}
        {s.denied > 0 && (
          <span className="status-bad">{t(`${s.denied} denied`, `ไม่อนุญาต ${s.denied}`)}</span>
        )}
        <svg
          width="12"
          height="12"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          aria-hidden
        >
          <path d="M9 6l6 6-6 6" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" />
        </svg>
        {last && <UndoButton history={historyOf(run, last.id)!} item={last} />}
      </summary>
      <div className="tools-b">
        {items.map((r, i) => (
          <ToolCard
            key={r.id}
            row={row + i}
            item={r}
            history={historyOf(run, r.id)}
            // Nothing to choose from: one click shows it.
            open={items.length === 1}
          />
        ))}
      </div>
    </details>
  );
}

/** Chat rows grouped like demo.html: user bubbles, Claude blocks holding text + tool cards. */
export function Messages({
  items,
  approvals,
  run,
  emptyHint,
  find = 0,
  onFindClose,
}: {
  items: ChatItem[];
  approvals: Approval[];
  run: RunInfo | null;
  emptyHint?: string;
  /** The find bar is open (above 0); goes up each time it is asked for. */
  find?: number;
  onFindClose?: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  // Null: the newest rows. Set while reading further back.
  const [picked, setPicked] = useState<Stretch | null>(null);
  // Another session: its newest rows.
  const chat = items[0]?.id;
  const [shownChat, setShownChat] = useState(chat);
  if (chat !== shownChat) {
    setShownChat(chat);
    setPicked(null);
  }
  useLayoutEffect(() => {
    stick.current = true;
  }, [chat]);
  const stretch = picked && picked.from < items.length ? picked : newest(items.length);
  const { from } = stretch;
  const end = stretch.to ?? items.length;
  const hiddenAfter = items.length - end;
  const atEnd = !hiddenAfter;
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el || !stick.current || !atEnd) return;
    el.scrollTop = el.scrollHeight;
    // Folded tool calls take little room: older rows fill the rest of the page.
    if (
      el.clientHeight &&
      el.scrollHeight <= el.clientHeight &&
      from &&
      items.length - from < MAX_ROWS
    )
      setPicked({ from: Math.max(0, from - PAGE_ROWS), to: null });
  }, [items, approvals, from, atEnd]);

  // What is being read stays where it is when rows come or go above it.
  const kept = useRef<{ el: Element; top: number } | null>(null);
  const showRows = (next: Stretch) => {
    const box = ref.current;
    if (!box) return;
    stick.current = false;
    const { top } = box.getBoundingClientRect();
    // Of an open group its cards, not the group: rows can come into it above what is read.
    const el = [...box.querySelectorAll('[data-row]:not(.tools[open])')].find(
      (x) =>
        !x.parentElement!.closest('details:not([open])') && x.getBoundingClientRect().bottom > top,
    );
    kept.current = el ? { el, top: el.getBoundingClientRect().top } : null;
    setPicked(next);
  };
  useLayoutEffect(() => {
    const k = kept.current;
    kept.current = null;
    if (k?.el.isConnected && ref.current)
      ref.current.scrollTop += k.el.getBoundingClientRect().top - k.top;
  }, [from, end]);

  // A message just sent is shown, also when it was written while reading further back.
  const last = items.at(-1);
  const sent = last?.kind === 'user' ? last.id : null;
  const known = useRef(sent);
  useEffect(() => {
    if (sent && known.current !== sent && !atEnd) {
      stick.current = true;
      setPicked(null);
    }
    known.current = sent;
  }, [sent, atEnd]);

  const counts = useRef({ query: '', rows: new WeakMap<ChatItem, number>() });
  const matchesIn = (it: ChatItem, query: string) => {
    if (counts.current.query !== query) counts.current = { query, rows: new WeakMap() };
    const { rows } = counts.current;
    let n = rows.get(it);
    if (n === undefined) {
      const re = findPattern(query);
      rows.set(it, (n = re ? (rowText(it).match(re)?.length ?? 0) : 0));
    }
    return n;
  };
  const sum = (list: ChatItem[], query: string) =>
    list.reduce((n, it) => n + matchesIn(it, query), 0);
  const outside: Outside = {
    from,
    to: end,
    before: (query) => sum(items.slice(0, from), query),
    after: (query) => sum(items.slice(end), query),
    next: (query, start, by) => {
      for (let i = by < 0 ? Math.min(start, items.length - 1) : start; items[i]; i += by)
        if (matchesIn(items[i]!, query)) return i;
      return -1;
    },
    show: (i) => {
      stick.current = false;
      setPicked(around(i, items.length));
    },
  };

  // The top group keeps its key when rows are added to it, so its open cards stay open.
  let start = from;
  while (start > 0 && items[start]?.kind !== 'user' && items[start - 1]!.kind !== 'user') start--;
  const groups: { key: string; at: number; user?: ChatItem; rows: ChatItem[] }[] = [];
  for (let i = from; i < end; i++) {
    const it = items[i]!;
    if (it.kind === 'user') groups.push({ key: it.id, at: i, user: it, rows: [] });
    else {
      const last = groups.at(-1);
      if (!last || last.user)
        groups.push({ key: `a-${items[last ? i : start]!.id}`, at: i, rows: [it] });
      else last.rows.push(it);
    }
  }
  const working = run && (run.state === 'running' || run.state === 'starting');
  return (
    <>
      {find > 0 && (
        <FindBar box={ref} asked={find} rows={outside} onClose={() => onFindClose?.()} />
      )}
      <div
        className="msgs"
        ref={ref}
        data-testid="messages"
        onScroll={(e) => {
          const el = e.currentTarget;
          const low = el.scrollHeight - el.scrollTop - el.clientHeight < 40;
          stick.current = low && atEnd;
          // Reading further up: no row leaves the top while new ones come in at the end.
          if (!low && !picked && from) setPicked(stretch);
          // Back at the end: the many rows added on the way can go.
          else if (low && atEnd && picked && end - from > MAX_ROWS) setPicked(null);
        }}
      >
        {from > 0 && (
          <Button
            size="sm"
            variant="ghost"
            // Clear of the find bar, which floats over the top of the chat.
            style={{ alignSelf: 'center', marginTop: 44 }}
            onClick={() => showRows(earlier(stretch, items.length))}
          >
            {t(`Show earlier messages (${from})`, `แสดงข้อความก่อนหน้า (${from})`)}
          </Button>
        )}
        {!items.length && !approvals.length && (
          <div className="muted msgs-empty">
            {emptyHint ?? t('Start chatting with Claude', 'เริ่มคุยกับ Claude ได้เลย')}
          </div>
        )}
        {groups.map((g) =>
          g.user?.kind === 'user' ? (
            <div key={g.key} className="msg-u-wrap" data-row={g.at}>
              {g.user.files && <AttachedFiles files={g.user.files} />}
              {g.user.text && <div className="msg-u">{g.user.text}</div>}
            </div>
          ) : (
            <div key={g.key} className="msg-a">
              <ClaudeWho />
              {g.rows.map((r, i) => {
                const row = g.at + i;
                if (isFolded(r)) {
                  if (isFolded(g.rows[i - 1])) return null; // in the group before it
                  let n = i + 1;
                  while (isFolded(g.rows[n])) n++;
                  // The same key when rows are added above it, so an open group stays open.
                  let first = row;
                  while (isFolded(items[first - 1])) first--;
                  return (
                    <ToolGroup
                      key={`g-${items[first]!.id}`}
                      row={row}
                      items={g.rows.slice(i, n) as ToolItem[]}
                      run={run}
                    />
                  );
                }
                return r.kind === 'assistant' ? (
                  <div key={r.id} className="msg-text" data-row={row}>
                    <Markdown text={r.text} notion={false} />
                  </div>
                ) : r.kind === 'tool' ? (
                  <ToolCard key={r.id} row={row} item={r} history={historyOf(run, r.id)} />
                ) : r.kind === 'notice' ? (
                  <div key={r.id} className={r.error ? 'status-bad' : 'muted'} data-row={row}>
                    {r.text}
                  </div>
                ) : null;
              })}
            </div>
          ),
        )}
        {hiddenAfter > 0 && (
          <div style={{ alignSelf: 'center', display: 'flex', gap: 8 }}>
            <Button
              size="sm"
              variant="ghost"
              onClick={() => showRows(later(stretch, items.length))}
            >
              {t(`Show later messages (${hiddenAfter})`, `แสดงข้อความถัดไป (${hiddenAfter})`)}
            </Button>
            <Button
              size="sm"
              variant="ghost"
              onClick={() => {
                stick.current = true;
                setPicked(null);
              }}
            >
              {t('Go to the newest', 'ไปข้อความล่าสุด')}
            </Button>
          </div>
        )}
        {run &&
          approvals.map((a) => (
            <div key={a.id} className="msg-a">
              <ClaudeWho />
              {a.kind === 'question' ? (
                <QuestionCard runId={run.id} approval={a} />
              ) : (
                <ApprovalCard runId={run.id} approval={a} />
              )}
            </div>
          ))}
        {working && !approvals.length && (
          <div className="muted thinking" aria-live="polite">
            <Spinner /> {t('Claude is working…', 'Claude กำลังทำงาน…')}
          </div>
        )}
        {run?.state === 'error' && (
          <div className="status-bad">{run.error ?? t('Something went wrong', 'เกิดข้อผิดพลาด')}</div>
        )}
      </div>
    </>
  );
}

function ApprovalCard({ runId, approval }: { runId: string; approval: Approval }) {
  const [busy, setBusy] = useState(false);
  const decide = async (d: 'allow' | 'allowSession' | 'deny') => {
    setBusy(true);
    try {
      await api.claude.decide(runId, approval.id, d);
    } catch (e) {
      toast(errMsg(e), 'bad');
      setBusy(false);
    }
  };
  const isEdit = approval.diff !== null;
  const cmd = typeof approval.input.command === 'string' ? approval.input.command : null;
  return (
    <div
      className="approve"
      data-testid="approval"
      role="group"
      aria-label={t('Permission request', 'คำขออนุญาต')}
    >
      <div className="approve-h">
        ⚠ {approval.title}
        {approval.diff && <span className="mono">{approval.diff.path}</span>}
      </div>
      {approval.diff ? (
        <div className="cm-host approve-diff">
          <Suspense
            fallback={<div className="fdiff-note">{t('Loading diff…', 'กำลังโหลด diff…')}</div>}
          >
            <FileDiff
              path={approval.diff.path}
              oldText={approval.diff.before}
              newText={approval.diff.after}
              mode="unified"
            />
          </Suspense>
        </div>
      ) : (
        <pre className="code approve-b">{cmd ?? JSON.stringify(approval.input, null, 2)}</pre>
      )}
      {approval.reason && <div className="hint approve-r">{approval.reason}</div>}
      <div className="approve-f">
        <Button size="sm" variant="green" disabled={busy} onClick={() => void decide('allow')}>
          Allow
        </Button>
        <Button size="sm" disabled={busy} onClick={() => void decide('allowSession')}>
          {isEdit
            ? t('Allow all edits in this session', 'Allow ทุกการแก้ใน session นี้')
            : t(`Allow ${approval.tool} in this session`, `Allow ${approval.tool} ใน session นี้`)}
        </Button>
        <Button
          size="sm"
          variant="red"
          style={{ marginLeft: 'auto' }}
          disabled={busy}
          onClick={() => void decide('deny')}
        >
          Deny
        </Button>
      </div>
    </div>
  );
}

export function Composer({
  draftId,
  mode,
  onMode,
  model,
  usage,
  onSend,
  suggestion,
  placeholder,
}: {
  /** Which unsent text this is (see `draftKey`). */
  draftId: string;
  mode: ClaudePermissionMode;
  onMode: (m: ClaudePermissionMode) => void;
  /** The model picker. */
  model: ReactNode;
  usage: ClaudeUsage | null;
  onSend: (draft: Draft) => Promise<void>;
  /** The likely next prompt: shown while the box is empty, taken with Tab. */
  suggestion: string | null;
  placeholder?: string;
}) {
  // In the store, so it is still there after another page, another session or a restart.
  const { text, files } = useClaude((s) => s.drafts[draftId]) ?? NO_DRAFT;
  const setDraft = useClaude((s) => s.setDraft);
  const setText = (v: string) => setDraft(draftId, (d) => ({ ...d, text: v }));
  const [sending, setSending] = useState(false);
  const [adding, setAdding] = useState(0);
  const [over, setOver] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const box = useRef<HTMLTextAreaElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  const ready = !sending && !adding && !!(text.trim() || files.length);

  const send = async () => {
    if (!ready) return;
    const draft = { text: text.trim(), files };
    setSending(true);
    // Clear at once: Claude may already be asking something before the send returns.
    setDraft(draftId, () => NO_DRAFT);
    try {
      await onSend(draft);
    } catch (e) {
      setDraft(draftId, (d) => (d.text || d.files.length ? d : draft));
      toast(errMsg(e), 'bad');
    } finally {
      setSending(false);
    }
  };

  const add = async (list: File[]) => {
    if (!list.length) return;
    setAdding((n) => n + 1);
    try {
      await addFiles(list, draftId);
    } finally {
      setAdding((n) => n - 1);
      box.current?.focus();
    }
  };
  const latest = useRef(add);
  useEffect(() => {
    latest.current = add;
  });

  // Files can be dropped anywhere on the chat, not only on the box.
  useEffect(() => {
    const chat = root.current?.closest<HTMLElement>('.chat');
    if (!chat) return;
    const hasFiles = (e: DragEvent) => !!e.dataTransfer?.types.includes('Files');
    const move = (e: DragEvent) => {
      if (!hasFiles(e)) return;
      e.preventDefault();
      setOver(true);
    };
    const leave = (e: DragEvent) => {
      if (!chat.contains(e.relatedTarget as Node | null)) setOver(false);
    };
    const drop = (e: DragEvent) => {
      if (!hasFiles(e)) return;
      e.preventDefault();
      setOver(false);
      void latest.current([...(e.dataTransfer?.files ?? [])]);
    };
    chat.addEventListener('dragover', move);
    chat.addEventListener('dragleave', leave);
    chat.addEventListener('drop', drop);
    return () => {
      chat.removeEventListener('dragover', move);
      chat.removeEventListener('dragleave', leave);
      chat.removeEventListener('drop', drop);
    };
  }, []);

  return (
    <div className="composer" ref={root}>
      <div className={`composer-box${over ? ' over' : ''}`}>
        {(files.length > 0 || adding > 0) && (
          <AttachedFiles
            files={files}
            adding={adding > 0}
            onRemove={(f) => {
              setDraft(draftId, (d) => ({ ...d, files: d.files.filter((x) => x.id !== f.id) }));
              void api.claude.detach(f.id).catch(() => {});
            }}
          />
        )}
        <div className="composer-text">
          <textarea
            ref={box}
            aria-label={t('Message to Claude', 'ข้อความถึง Claude')}
            placeholder={
              over
                ? t('Drop files to attach them', 'วางไฟล์เพื่อแนบ')
                : (suggestion ??
                  placeholder ??
                  t(
                    'Continue… paste an image or drop files here to attach them',
                    'สั่งงานต่อ… วางรูปหรือลากไฟล์มาที่นี่เพื่อแนบ',
                  ))
            }
            value={text}
            onChange={(e) => setText(e.target.value)}
            onPaste={(e) => {
              const pasted = filesOf(e.clipboardData);
              if (!pasted.length) return;
              e.preventDefault();
              void add(pasted);
            }}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {
                e.preventDefault();
                void send();
              } else if (e.key === 'Tab' && !e.shiftKey && !text && suggestion) {
                e.preventDefault();
                setText(suggestion);
              }
            }}
          />
          {suggestion && !text && !over && (
            <button
              type="button"
              className="composer-tab"
              tabIndex={-1}
              aria-label={t('Use the suggestion', 'ใช้ข้อความแนะนำ')}
              onClick={() => {
                setText(suggestion);
                box.current?.focus();
              }}
            >
              Tab
            </button>
          )}
        </div>
        <div className="row between">
          <Button
            size="sm"
            variant="ghost"
            className="composer-attach"
            aria-label={t('Attach files', 'แนบไฟล์')}
            title={t('Attach files', 'แนบไฟล์')}
            onClick={() => picker.current?.click()}
          >
            <Icon name="clip" size={16} />
          </Button>
          <input
            ref={picker}
            type="file"
            multiple
            hidden
            data-testid="attach-input"
            onChange={(e) => {
              const picked = [...(e.target.files ?? [])];
              // So the same file can be picked again.
              e.target.value = '';
              void add(picked);
            }}
          />
          <Segmented
            label={t('Permission mode', 'โหมดสิทธิ์')}
            options={CLAUDE_MODES.map((m) => ({ value: m, label: MODE_LABEL[m] }))}
            value={mode}
            onChange={onMode}
          />
          <span className="muted num" style={{ fontSize: 'var(--fs-sm)' }} data-testid="usage">
            {usage ? usageText(usage) : ''}
          </span>
          <div className="composer-send">
            {model}
            <Button size="sm" variant="primary" disabled={!ready} onClick={() => void send()}>
              {t('Send ↵', 'ส่ง ↵')}
            </Button>
          </div>
        </div>
      </div>
    </div>
  );
}
