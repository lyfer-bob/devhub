import { useState } from 'react';
import { useMutation, useQuery } from '@tanstack/react-query';
import { relativeTime, t, type ClaudeProject } from '@devhub/shared';
import { Button, Icon, Input, Spinner, Tag } from '@devhub/ui';
import { api } from '../../lib/api';
import { FolderButton } from '../../lib/FolderButton';
import { queryClient } from '../../lib/query';
import { toast } from '../../stores/toast';
import { confirmAction } from '../../stores/confirm';
import { useClaude } from './store';
import { errMsg } from './util';

export const ck = {
  projects: ['claude', 'projects'] as const,
  sessions: (pid: number) => ['claude', 'sessions', pid] as const,
  history: (pid: number, sid: string) => ['claude', 'history', pid, sid] as const,
  models: (pid: number) => ['claude', 'models', pid] as const,
  auth: ['claude', 'auth'] as const,
};

export function useProjects() {
  return useQuery({ queryKey: ck.projects, queryFn: api.claude.projects });
}

function AddProject({ onDone }: { onDone: () => void }) {
  const [path, setPath] = useState('');
  const add = useMutation({
    mutationFn: (p: string) => api.claude.addProject(p),
    onSuccess: (p) => {
      void queryClient.invalidateQueries({ queryKey: ck.projects });
      useClaude.getState().openProject(p.id);
      onDone();
    },
    onError: (e) => toast(errMsg(e), 'bad'),
  });
  return (
    <form
      className="row"
      style={{ padding: '0 6px 8px', flexWrap: 'wrap', gap: 6 }}
      onSubmit={(e) => {
        e.preventDefault();
        if (path.trim()) add.mutate(path.trim());
      }}
    >
      <FolderButton variant="primary" disabled={add.isPending} onPick={(p) => add.mutate(p)} />
      <Input
        className="mono"
        aria-label={t('Project folder path', 'path ของโฟลเดอร์โปรเจกต์')}
        placeholder={t('or paste its path', 'หรือวาง path')}
        style={{ flex: '1 1 120px' }}
        value={path}
        autoFocus
        onChange={(e) => setPath(e.target.value)}
        onKeyDown={(e) => e.key === 'Escape' && onDone()}
      />
      <Button type="submit" size="sm" disabled={add.isPending || !path.trim()}>
        {t('Add', 'เพิ่ม')}
      </Button>
    </form>
  );
}

async function removeSession(pid: number, sid: string, title: string) {
  const ok = await confirmAction({
    title: t(`Delete session “${title}”?`, `ลบ session “${title}”?`),
    body: t(
      'The session file moves to the Trash (you can restore it from there) and also disappears from `claude --resume` in the terminal',
      'ไฟล์ของ session จะถูกย้ายไปถังขยะ (กู้คืนได้จากถังขยะ) และจะหายจาก `claude --resume` ใน Terminal ด้วย',
    ),
    ok: t('Delete', 'ลบ'),
    danger: true,
  });
  if (!ok) return;
  try {
    await api.claude.deleteSession(pid, sid);
    if (useClaude.getState().sessionId === sid) useClaude.getState().openSession(null);
    await queryClient.invalidateQueries({ queryKey: ck.sessions(pid) });
    toast(t('Session moved to the Trash', 'ย้าย session ไปถังขยะแล้ว'));
  } catch (e) {
    toast(errMsg(e), 'bad');
  }
}

function Sessions({ project }: { project: ClaudeProject }) {
  const sessionId = useClaude((s) => s.sessionId);
  const runs = useClaude((s) => s.runs);
  const runId = useClaude((s) => s.runId);
  const q = useQuery({
    queryKey: ck.sessions(project.id),
    queryFn: () => api.claude.sessions(project.id),
  });
  const newOpen = !sessionId && !runId;
  return (
    <div role="list" aria-label={t(`Sessions of ${project.name}`, `session ของ ${project.name}`)}>
      <button
        className={`sess new${newOpen ? ' on' : ''}`}
        onClick={() => useClaude.getState().openSession(null)}
      >
        {t('+ New session', '+ session ใหม่')}
      </button>
      {q.isLoading && (
        <div className="sess">
          <Spinner />
        </div>
      )}
      {q.error && <div className="sess status-bad">{errMsg(q.error)}</div>}
      {q.data?.map((s) => {
        const live = Object.values(runs).find((r) => r.sessionId === s.id);
        const busy = live && (live.state === 'running' || live.state === 'starting');
        return (
          <div key={s.id} role="listitem" className="sess-row">
            <button
              className={`sess${s.id === sessionId ? ' on' : ''}`}
              onClick={() => useClaude.getState().openSession(s.id)}
              title={s.title}
            >
              <span className="sess-t">
                {busy ? (
                  <span className="live-dot" aria-label={t('Working', 'กำลังทำงาน')} />
                ) : live?.activity.length ? (
                  <span
                    className="live-dot"
                    aria-label={t('Background task running', 'มีงานเบื้องหลังรันอยู่')}
                  />
                ) : null}
                {s.title}
              </span>
              <span className="muted sess-m">
                {relativeTime(Math.floor(s.lastModified / 1000))}
                {s.gitBranch ? ` · ${s.gitBranch}` : ''}
                {s.tag && (
                  <Tag tone="accent" className="sess-tag">
                    {s.tag}
                  </Tag>
                )}
                {live?.approvals.length ? (
                  <Tag tone="yellow" className="sess-tag">
                    {t('Needs approval', 'รออนุมัติ')}
                  </Tag>
                ) : null}
              </span>
            </button>
            <button
              className="btn ghost sm sess-del"
              title={t('Delete session', 'ลบ session')}
              aria-label={t(`Delete session ${s.title}`, `ลบ session ${s.title}`)}
              disabled={!!busy}
              onClick={() => void removeSession(project.id, s.id, s.title)}
            >
              🗑
            </button>
          </div>
        );
      })}
      {q.data && !q.data.length && (
        <div className="sess muted">{t('No sessions yet', 'ยังไม่มี session')}</div>
      )}
    </div>
  );
}

export function Sidebar() {
  const projects = useProjects();
  const projectId = useClaude((s) => s.projectId);
  const [asked, setAsked] = useState(false);
  // With no project yet, adding one is the only thing to do here.
  const adding = asked || projects.data?.length === 0;
  return (
    <div className="card claude-side" aria-label={t('Projects', 'โปรเจกต์')}>
      <div className="row between" style={{ padding: '4px 6px 8px' }}>
        <b>{t('Projects', 'โปรเจกต์')}</b>
        <Button size="sm" variant="ghost" onClick={() => setAsked((a) => !a)}>
          {t('+ Add', '+ เพิ่ม')}
        </Button>
      </div>
      {adding && <AddProject onDone={() => setAsked(false)} />}
      {projects.data?.length === 0 && (
        <p className="hint" style={{ padding: '0 8px' }}>
          {t(
            'Add a project folder and the sessions you opened in the terminal show up here',
            'เพิ่มโฟลเดอร์โปรเจกต์ แล้ว session ที่เคยเปิดใน terminal จะขึ้นที่นี่',
          )}
        </p>
      )}
      {projects.data?.map((p) => (
        <div key={p.id}>
          <div
            className={`proj${p.id === projectId ? ' on' : ''}`}
            role="button"
            tabIndex={0}
            title={p.path}
            onClick={() => useClaude.getState().openProject(p.id === projectId ? null : p.id)}
            onKeyDown={(e) =>
              (e.key === 'Enter' || e.key === ' ') &&
              useClaude.getState().openProject(p.id === projectId ? null : p.id)
            }
          >
            <Icon name="tasks" size={14} />
            <span className="nm">{p.name}</span>
            <button
              className="btn ghost sm proj-x"
              aria-label={t(`Remove ${p.name}`, `เอา ${p.name} ออก`)}
              title={t(
                'Remove from the list (files and sessions are kept)',
                'เอาออกจากรายการ (ไม่ลบไฟล์หรือ session)',
              )}
              onClick={(e) => {
                e.stopPropagation();
                void api.claude.removeProject(p.id).then(() => {
                  if (useClaude.getState().projectId === p.id)
                    useClaude.getState().openProject(null);
                  void queryClient.invalidateQueries({ queryKey: ck.projects });
                });
              }}
            >
              ×
            </button>
          </div>
          {p.id === projectId && <Sessions project={p} />}
        </div>
      ))}
    </div>
  );
}
