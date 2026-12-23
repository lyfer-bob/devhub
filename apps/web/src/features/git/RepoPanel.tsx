import { useMemo, useState } from 'react';
import * as Dialog from '@radix-ui/react-dialog';
import { useMutation } from '@tanstack/react-query';
import { Button } from '@devhub/ui';
import { relativeTime, t, type GitRef, type PullInfo } from '@devhub/shared';
import { api } from '../../lib/api';
import { queryClient, qk } from '../../lib/query';
import { confirmAction } from '../../stores/confirm';
import { AddRepoForm } from './AddRepoForm';
import { laneColor } from './colors';
import { useRefs, useRepos } from './queries';
import { branchStatus } from './refs';
import { useGit } from './store';
import type { LogState } from './useGitLog';
import { CompareDialog } from './CompareDialog';
import { TaskChip, useTaskLinks } from '../tasks/links';
import { PrBadge } from '../github/PrBadge';
import { useRepoPrs } from '../github/queries';

function Section({
  title,
  refs,
  log,
  prs,
}: {
  title: string;
  refs: GitRef[];
  log: LogState;
  prs?: Map<string, PullInfo>;
}) {
  const select = useGit((s) => s.select);
  const setCompare = useGit((s) => s.setCompare);
  const setSearch = useGit((s) => s.setSearch);
  const activeRef = useGit((s) => s.activeRef);
  const setActiveRef = useGit((s) => s.setActiveRef);
  if (!refs.length) return null;
  return (
    <>
      <div className="nav-label" style={{ paddingLeft: 6 }}>
        {title} <span className="num">({refs.length})</span>
      </div>
      {refs.map((r) => {
        const i = log.indexOf.get(r.sha);
        const color =
          i !== undefined && log.rows[i] ? laneColor(log.rows[i].color) : 'var(--faint)';
        const status = r.kind === 'head' ? branchStatus(r) : '';
        const pr = r.kind === 'head' ? prs?.get(r.name) : undefined;
        const key = `${r.kind}:${r.name}`;
        // Stays marked until another branch is picked; before that, the checked-out one.
        const on = activeRef ? activeRef === key : r.current;
        return (
          <button
            key={key}
            className={`branch${on ? ' on' : ''}`}
            aria-current={on || undefined}
            title={`${r.name} · ${relativeTime(r.date)}`}
            data-testid={`ref-${r.name}`}
            onClick={() => {
              setCompare(null);
              setSearch(null);
              setActiveRef(key);
              select(r.sha, true);
            }}
          >
            {r.kind === 'head' && <span className="sdot" style={{ background: color }} />}
            <span className={`name mono${r.kind === 'head' ? '' : ' muted'}`}>
              {r.current ? <b>{r.name}</b> : r.name}
            </span>
            {pr && <PrBadge pr={pr} />}
            <span className="ab">{status || relativeTime(r.date)}</span>
          </button>
        );
      })}
    </>
  );
}

export function RepoPanel({ repoId, log }: { repoId: number; log: LogState }) {
  const repos = useRepos();
  const refs = useRefs(repoId);
  const links = useTaskLinks();
  const gh = useRepoPrs(repoId);
  const setRepo = useGit((s) => s.setRepo);
  const setCompare = useGit((s) => s.setCompare);
  const [adding, setAdding] = useState(false);
  const [comparing, setComparing] = useState(false);
  const remove = useMutation({
    mutationFn: () => api.removeRepo(repoId),
    onSuccess: (list) => {
      queryClient.setQueryData(qk.repos, list);
      setRepo(list[0]?.id ?? null);
    },
  });

  const groups = useMemo(() => {
    const all = refs.data?.refs ?? [];
    const byDate = (a: GitRef, b: GitRef) => b.date - a.date;
    return {
      local: all
        .filter((r) => r.kind === 'head')
        .sort((a, b) => Number(b.current) - Number(a.current) || byDate(a, b)),
      remote: all.filter((r) => r.kind === 'remote').sort(byDate),
      tags: all.filter((r) => r.kind === 'tag').sort(byDate),
    };
  }, [refs.data]);

  const head = refs.data?.headBranch;
  const def = refs.data?.defaultBranch;
  const headTask = head ? links.byBranch.get(head) : undefined;

  return (
    <div className="card git-col" style={{ padding: 8 }}>
      <div className="row" style={{ marginBottom: 10, gap: 6 }}>
        <select
          className="input"
          aria-label={t('Choose repo', 'เลือก repo')}
          value={repoId}
          onChange={(e) =>
            e.target.value === 'add' ? setAdding(true) : setRepo(Number(e.target.value))
          }
        >
          {repos.data?.map((r) => (
            <option key={r.id} value={r.id}>
              {r.name}
            </option>
          ))}
          <option value="add">{t('+ Add repo…', '+ เพิ่ม repo…')}</option>
        </select>
      </div>
      {gh.data?.error && (
        <div className="hint status-bad" style={{ marginBottom: 6 }} title={gh.data.error}>
          GitHub: {gh.data.error}
        </div>
      )}
      {headTask && (
        <div className="row" style={{ marginBottom: 8 }}>
          <TaskChip lt={headTask} />
        </div>
      )}
      <div className="scroll">
        <Section title="Local" refs={groups.local} log={log} prs={gh.byBranch} />
        <Section title="Remote" refs={groups.remote} log={log} />
        <Section title="Tags" refs={groups.tags} log={log} />
      </div>
      <div
        className="mt"
        style={{ padding: '0 4px', display: 'flex', flexDirection: 'column', gap: 6 }}
      >
        {head && def && head !== def && (
          <Button
            size="sm"
            style={{ width: '100%', justifyContent: 'center' }}
            onClick={() => setCompare({ base: def, head })}
          >
            {t(`Compare with ${def}`, `Compare กับ ${def}`)}
          </Button>
        )}
        <Button
          size="sm"
          variant="ghost"
          style={{ width: '100%', justifyContent: 'center' }}
          onClick={() => setComparing(true)}
        >
          {t('Compare 2 branches/commits…', 'เทียบ 2 branch/commit…')}
        </Button>
        <Button
          size="sm"
          variant="ghost"
          style={{ width: '100%', justifyContent: 'center' }}
          onClick={async () => {
            const ok = await confirmAction({
              title: t('Remove this repo from the list?', 'เอา repo นี้ออกจากรายการ?'),
              body: t('No files on disk are deleted.', 'ไม่ลบไฟล์ใด ๆ บนดิสก์'),
              ok: t('Remove', 'เอาออก'),
            });
            if (ok) remove.mutate();
          }}
        >
          {t('Remove repo from list', 'เอา repo ออกจากรายการ')}
        </Button>
      </div>

      <Dialog.Root open={adding} onOpenChange={setAdding}>
        <Dialog.Portal>
          <Dialog.Overlay className="overlay" />
          <Dialog.Content className="dialog-sm" aria-describedby={undefined}>
            <Dialog.Title style={{ fontSize: 'var(--fs-md)' }}>
              {t('Add a git repository', 'เพิ่ม git repository')}
            </Dialog.Title>
            <div className="hint">
              {t(
                'Paste the full folder path (a subfolder of the repo works too)',
                'วาง path เต็มของโฟลเดอร์ (โฟลเดอร์ย่อยใน repo ก็ได้)',
              )}
            </div>
            <AddRepoForm onDone={() => setAdding(false)} />
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>
      <CompareDialog
        open={comparing}
        onOpenChange={setComparing}
        refs={refs.data?.refs ?? []}
        defaults={{ base: def ?? '', head: head ?? '' }}
        onCompare={(c) => {
          setCompare(c);
          setComparing(false);
        }}
      />
    </div>
  );
}
