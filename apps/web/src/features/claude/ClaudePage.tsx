import { lazy, Suspense, useEffect, useMemo, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { Link } from '@tanstack/react-router';
import {
  PAGES,
  latestTodos,
  t,
  type ChatItem,
  type ClaudeEffort,
  type ClaudeModel,
  type ClaudePermissionMode,
  type ClaudeProject,
} from '@devhub/shared';
import { Button, EmptyState, Icon, Input, Tag } from '@devhub/ui';
import { api } from '../../lib/api';
import { queryClient } from '../../lib/query';
import { onClaudeEvent } from '../../lib/ws';
import { toast } from '../../stores/toast';
import '../git/git.css';
import './claude.css';
import { Composer, Messages } from './Chat';
import { Sidebar, ck, sessionTitle, useProjects } from './Sidebar';
import { TrustCard } from './TrustCard';
import { ModelPicker } from './ModelPicker';
import { RunningBar } from './RunningBar';
import { useFindKey } from './FindBar';
import { openFile, useFileView, useLinkHandlers } from './openLinks';
import { draftKey, useClaude, type Draft } from './store';
import { changedFiles, errMsg, firstLine, modelView, sumUsage } from './util';
import { TaskChip, taskTitle, useTaskLinks } from '../tasks/links';
import { MdLinks } from '../tasks/markdown';

const FileViewer = lazy(() => import('./FileViewer'));

const EMPTY: ChatItem[] = [];
const CONNECTIONS_PATH = PAGES.find((p) => p.id === 'connections')!.path;

/** Live events → store; on mount, catch up with the runs that are open in the core. */
function useLiveRuns() {
  useEffect(() => {
    const off = onClaudeEvent((ev) => useClaude.getState().onEvent(ev));
    void api.claude.runs().then(async (runs) => {
      const s = useClaude.getState();
      for (const r of runs) {
        // Also the ones known here: nothing listened while another page was open.
        s.onEvent({ type: 'claude.run', run: r });
        s.setRunItems(r.id, await api.claude.runItems(r.id));
      }
      // Re-attach the open session to its run after a reload.
      const st = useClaude.getState();
      if (st.sessionId && !st.runId) st.openSession(st.sessionId);
    });
    return off;
  }, []);
}

function AuthNotice() {
  const q = useQuery({ queryKey: ck.auth, queryFn: api.claude.auth, staleTime: 60_000 });
  if (!q.data || q.data.ready) return null;
  return (
    <div className="notice claude-auth" role="status">
      {q.data.mode === 'api'
        ? t('No Claude API key saved yet', 'ยังไม่ได้บันทึก Claude API key')
        : t(
            'Claude Code is not logged in on this machine. Open a terminal and run claude → /login',
            'ยังไม่ได้ login Claude Code ในเครื่องนี้ เปิด terminal แล้วพิมพ์ claude → /login',
          )}{' '}
      · <Link to={CONNECTIONS_PATH}>{t('Go to Connections', 'ไปหน้า Connections')}</Link>{' '}
      <Button size="sm" variant="ghost" onClick={() => void q.refetch()}>
        {t('Check again', 'ตรวจอีกครั้ง')}
      </Button>
    </div>
  );
}

function SessionTitle({
  projectId,
  sessionId,
  title,
  tag,
}: {
  projectId: number;
  sessionId: string;
  title: string;
  tag?: string;
}) {
  const [edit, setEdit] = useState<null | 'title' | 'tag'>(null);
  const [value, setValue] = useState('');
  const save = async () => {
    try {
      if (edit === 'title' && value.trim())
        await api.claude.rename(projectId, sessionId, value.trim());
      if (edit === 'tag') await api.claude.tag(projectId, sessionId, value.trim() || null);
    } catch (e) {
      toast(errMsg(e), 'bad');
    }
    setEdit(null);
  };
  if (edit)
    return (
      <form
        className="row"
        style={{ flex: 1 }}
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
      >
        <Input
          aria-label={edit === 'title' ? t('Session name', 'ชื่อ session') : t('Tag', 'แท็ก')}
          value={value}
          autoFocus
          onChange={(e) => setValue(e.target.value)}
          onBlur={() => void save()}
          onKeyDown={(e) => e.key === 'Escape' && setEdit(null)}
        />
      </form>
    );
  return (
    <span className="chat-title">
      <button
        className="linkish"
        title={t('Rename', 'เปลี่ยนชื่อ')}
        onClick={() => {
          setValue(title);
          setEdit('title');
        }}
      >
        {title}
      </button>
      {tag ? (
        <Tag tone="accent">
          <button
            className="linkish"
            onClick={() => {
              setValue(tag);
              setEdit('tag');
            }}
          >
            {tag}
          </button>
        </Tag>
      ) : (
        <Button
          size="sm"
          variant="ghost"
          onClick={() => {
            setValue('');
            setEdit('tag');
          }}
        >
          {t('+ Tag', '+ แท็ก')}
        </Button>
      )}
    </span>
  );
}

function PlanPanel({ items, projectId }: { items: ChatItem[]; projectId: number | null }) {
  const todos = useMemo(() => latestTodos(items), [items]);
  const files = useMemo(() => changedFiles(items), [items]);
  const sessionId = useClaude((s) => s.sessionId);
  const linked = useTaskLinks().bySession.get(sessionId ?? '');
  return (
    <div className="card claude-plan">
      <div className="card-h">{t("Claude's plan", 'แผนงานของ Claude')}</div>
      <div className="card-b todo" data-testid="todos">
        {todos.length ? (
          todos.map((t, i) => (
            <div key={i}>
              <span
                className={`chk${t.status === 'completed' ? ' done' : t.status === 'in_progress' ? ' doing' : ''}`}
              >
                {t.status === 'completed' ? '✓' : ''}
              </span>
              <span
                className={
                  t.status === 'completed' ? 'done-t' : t.status === 'pending' ? 'muted' : ''
                }
              >
                {t.status === 'in_progress' && t.activeForm ? t.activeForm : t.content}
              </span>
            </div>
          ))
        ) : (
          <span className="muted">{t('No plan yet', 'ยังไม่มีแผน')}</span>
        )}
      </div>
      <div className="card-h" style={{ borderTop: '1px solid var(--border)' }}>
        {t('Changed files', 'ไฟล์ที่แก้')}
      </div>
      <div className="filelist" style={{ padding: '6px 0' }} data-testid="changed-files">
        {files.length ? (
          files.map((f) => (
            <div key={f.path} title={f.path}>
              <Tag tone={f.kind === 'A' ? 'green' : 'yellow'}>{f.kind}</Tag>
              <button
                type="button"
                className="linkish mono p"
                onClick={() => projectId !== null && void openFile(projectId, f.path)}
              >
                {f.path.split(/[\\/]/).pop()}
              </button>
              <span className="muted">×{f.count}</span>
            </div>
          ))
        ) : (
          <span className="muted" style={{ padding: '0 14px' }}>
            {t('None yet', 'ยังไม่มี')}
          </span>
        )}
      </div>
      <div className="card-h" style={{ borderTop: '1px solid var(--border)' }}>
        {t('Linked task', 'Task ที่ผูกไว้')}
      </div>
      <div className="card-b muted">
        {linked ? (
          <TaskChip lt={linked} />
        ) : (
          t(
            'No task linked: open a task on the Tasks page and click "Start this task"',
            'ยังไม่ได้ผูก task: เปิด task ในหน้า Tasks แล้วกด "เริ่มทำ task นี้"',
          )
        )}
      </div>
    </div>
  );
}

function ChatPane({ project }: { project: ClaudeProject }) {
  const projectId = project.id;
  const trusted = !project.untrusted.length;
  const links = useTaskLinks();
  const [find, setFind] = useState(0);
  useFindKey(() => setFind((n) => n + 1));
  const sessionId = useClaude((s) => s.sessionId);
  const runId = useClaude((s) => s.runId);
  const run = useClaude((s) => (runId ? s.runs[runId] : undefined)) ?? null;
  const runItems = useClaude((s) => (runId ? s.items[runId] : undefined)) ?? EMPTY;
  const base = useClaude((s) => (runId ? s.base[runId] : undefined)) ?? EMPTY;
  const draftMode = useClaude((s) => s.draftMode);
  const sessions = useQuery({
    queryKey: ck.sessions(projectId),
    queryFn: () => api.claude.sessions(projectId),
  });
  const session = sessions.data?.find((s) => s.id === sessionId);
  const linked =
    (sessionId ? links.bySession.get(sessionId) : undefined) ??
    (session?.gitBranch ? links.byBranch.get(session.gitBranch) : undefined);
  // History is a snapshot: while a run streams into this session we keep showing run rows.
  const history = useQuery({
    queryKey: ck.history(projectId, sessionId ?? ''),
    queryFn: () => api.claude.history(projectId, sessionId!),
    enabled: !!sessionId && !run,
    staleTime: Infinity,
  });

  const items = run
    ? base.length
      ? [...base, ...runItems.filter((r) => !base.some((b) => b.id === r.id))]
      : runItems
    : (history.data?.items ?? EMPTY);
  const open = useLinkHandlers(projectId, items);
  const usage = run
    ? sumUsage(
        history.data?.usage ?? {
          inputTokens: 0,
          outputTokens: 0,
          cacheReadTokens: 0,
          costUsd: null,
        },
        run.usage,
      )
    : (history.data?.usage ?? null);
  const mode = run?.mode ?? draftMode;
  const live = run && run.state !== 'ended' && run.state !== 'error';
  const working = run && (run.state === 'running' || run.state === 'starting');

  // Asks Claude Code (about 0.4 s, no model is called), so the list matches its version and login.
  const models = useQuery({
    queryKey: ck.models(projectId),
    queryFn: () => api.claude.models(projectId),
    enabled: trusted,
    staleTime: 10 * 60_000,
  });
  const draftModel = useClaude((s) => s.draftModel);
  const draftEffort = useClaude((s) => s.draftEffort);
  const model = modelView(models.data, live ? run : null, {
    model: draftModel,
    effort: draftEffort,
  });

  const pickModel = async (p: { model?: ClaudeModel; effort?: ClaudeEffort }) => {
    try {
      // Without Auto mode Claude Code would ask anyway: show the mode that really applies.
      if (p.model && !p.model.auto && mode === 'auto') {
        await setMode('default');
        toast(
          t(
            `${p.model.name} has no Auto mode: switched to Default`,
            `${p.model.name} ไม่มีโหมด Auto จึงเปลี่ยนเป็น Default`,
          ),
        );
      }
      if (live)
        await api.claude.setModel(run.id, {
          ...(p.model ? { model: p.model.value } : {}),
          ...(p.effort ? { effort: p.effort } : {}),
        });
      // Kept for the next session too, like Claude Code.
      useClaude.setState({
        ...(p.model ? { draftModel: p.model.value } : {}),
        ...(p.effort ? { draftEffort: p.effort } : {}),
      });
    } catch (e) {
      toast(errMsg(e), 'bad');
    }
  };

  const setMode = async (m: ClaudePermissionMode) => {
    if (live) await api.claude.setMode(run.id, m).catch((e) => toast(errMsg(e), 'bad'));
    else useClaude.setState({ draftMode: m });
  };

  const send = async ({ text, files }: Draft) => {
    const ids = files.map((f) => f.id);
    if (live) {
      await api.claude.send(run.id, text, ids);
      return;
    }
    const r = await api.claude.start({
      projectId,
      sessionId,
      prompt: text,
      files: ids,
      mode,
      // A model this Claude Code no longer has falls back to its default.
      model:
        !models.data || models.data.models.some((m) => m.value === draftModel) ? draftModel : null,
      effort: draftEffort,
    });
    useClaude.getState().startedRun(r, sessionId ? (history.data?.items ?? []) : []);
  };

  const fork = async () => {
    if (!sessionId) return;
    try {
      const f = await api.claude.fork(projectId, sessionId);
      await queryClient.invalidateQueries({ queryKey: ck.sessions(projectId) });
      useClaude.getState().openSession(f.sessionId);
      toast(t('Forked into a new session', 'Fork เป็น session ใหม่แล้ว'));
    } catch (e) {
      toast(errMsg(e), 'bad');
    }
  };

  return (
    <div className="card chat" data-testid="chat">
      <div className="card-h">
        {session ? (
          <SessionTitle
            projectId={projectId}
            sessionId={session.id}
            title={sessionTitle(session, sessionId ? links.bySession.get(sessionId) : undefined)}
            tag={session.tag}
          />
        ) : (
          <span className="chat-title">
            {sessionId
              ? linked
                ? taskTitle(linked)
                : firstLine(items)
              : t('New session', 'session ใหม่')}
          </span>
        )}
        {session?.gitBranch && <Tag tone="accent">{session.gitBranch}</Tag>}
        {linked && <TaskChip lt={linked} short />}
        <div className="row" style={{ marginLeft: 'auto' }}>
          <Button
            size="sm"
            variant="ghost"
            onClick={() => setFind((n) => n + 1)}
            aria-label={t('Find in this session', 'ค้นหาใน session นี้')}
            title={t('Find in this session (Cmd/Ctrl+F)', 'ค้นหาใน session นี้ (Cmd/Ctrl+F)')}
          >
            <Icon name="search" size={14} />
          </Button>
          {sessionId && (
            <Button size="sm" variant="ghost" onClick={() => void fork()} disabled={!!working}>
              Fork
            </Button>
          )}
          {working && (
            <Button
              size="sm"
              variant="ghost"
              onClick={() =>
                void api.claude.interrupt(run.id).catch((e) => toast(errMsg(e), 'bad'))
              }
            >
              Stop
            </Button>
          )}
        </div>
      </div>
      <MdLinks.Provider value={open}>
        <Messages
          items={items}
          approvals={run?.approvals ?? []}
          run={run}
          find={find}
          onFindClose={() => {
            setFind(0);
            document.querySelector<HTMLElement>('.composer textarea')?.focus();
          }}
          emptyHint={
            history.isLoading
              ? t('Loading history…', 'กำลังโหลดประวัติ…')
              : history.error
                ? errMsg(history.error)
                : sessionId
                  ? undefined
                  : t(
                      'New session in this folder · the mode below decides when Claude asks first',
                      'session ใหม่ในโฟลเดอร์นี้ · โหมดด้านล่างกำหนดว่า Claude จะถามก่อนเมื่อไร',
                    )
          }
        />
        {run && <RunningBar run={run} />}
        {trusted ? (
          <Composer
            draftId={draftKey(projectId, sessionId)}
            suggestion={run?.state === 'idle' ? run.suggestion : null}
            mode={mode}
            onMode={(m) => void setMode(m)}
            model={
              <ModelPicker
                models={models.data?.models ?? []}
                view={model}
                loading={models.isLoading}
                error={models.error ? errMsg(models.error) : null}
                onPick={(p) => void pickModel(p)}
              />
            }
            usage={usage}
            onSend={send}
            placeholder={
              sessionId && !live
                ? t('Type to continue this session…', 'พิมพ์เพื่อทำ session นี้ต่อ…')
                : undefined
            }
          />
        ) : (
          <TrustCard project={project} />
        )}
      </MdLinks.Provider>
    </div>
  );
}

export default function ClaudePage() {
  useLiveRuns();
  const projects = useProjects();
  const projectId = useClaude((s) => s.projectId);
  const runId = useClaude((s) => s.runId);
  const sessionId = useClaude((s) => s.sessionId);
  const runItems = useClaude((s) => (runId ? s.items[runId] : undefined)) ?? EMPTY;
  const base = useClaude((s) => (runId ? s.base[runId] : undefined)) ?? EMPTY;
  const history = useQuery({
    queryKey: ck.history(projectId ?? 0, sessionId ?? ''),
    queryFn: () => api.claude.history(projectId!, sessionId!),
    enabled: false,
  });
  const project = projects.data?.find((p) => p.id === projectId);
  const viewing = useFileView((s) => !!s.file);
  const panelItems = runId ? [...base, ...runItems] : (history.data?.items ?? EMPTY);

  return (
    <div className="page" data-testid="page-claude">
      <AuthNotice />
      <div className="split claude">
        <Sidebar />
        {project ? (
          <ChatPane key={project.id} project={project} />
        ) : (
          <div className="card chat">
            <EmptyState
              icon={<Icon name="claude" size={22} />}
              title={t('Choose a project', 'เลือกโปรเจกต์')}
            >
              <p className="muted">
                {t(
                  'Add a project folder on the left. Sessions started from Claude Code in the terminal show up here to continue',
                  'เพิ่มโฟลเดอร์โปรเจกต์ทางซ้าย session ที่เริ่มจาก Claude Code ใน terminal จะขึ้นมาให้ทำต่อได้ที่นี่',
                )}
              </p>
            </EmptyState>
          </div>
        )}
        <PlanPanel items={panelItems} projectId={projectId} />
      </div>
      {viewing && (
        <Suspense fallback={null}>
          <FileViewer />
        </Suspense>
      )}
    </div>
  );
}
