import { useState, type FormEvent } from 'react';
import { useMutation, useQuery } from '@tanstack/react-query';
import { t } from '@devhub/shared';
import { Button, Input } from '@devhub/ui';
import { ApiFailure, api } from '../../lib/api';
import { FolderButton } from '../../lib/FolderButton';
import { queryClient, qk } from '../../lib/query';
import { toast } from '../../stores/toast';
import { useGit } from './store';
import { useRepos } from './queries';

/** The clone that is running, also one started before this form was closed and opened again. */
export function useClone() {
  return useQuery({
    queryKey: qk.clone,
    queryFn: api.cloning,
    refetchInterval: (q) => (q.state.data ? 500 : false),
    staleTime: 0,
  });
}

/** The folder a path is in; '' for none. */
const parentOf = (path = '') => path.replace(/[\\/][^\\/]+[\\/]?$/, '');

/** `git clone` into a chosen folder, with the git sign-in already on this computer. */
export function CloneForm({ onDone }: { onDone?: () => void }) {
  const repos = useRepos();
  const repoId = useGit((s) => s.repoId);
  const setRepo = useGit((s) => s.setRepo);
  const [url, setUrl] = useState('');
  // Next to the open repo, until the user picks another folder.
  const [picked, setPicked] = useState<string | null>(null);
  const open = repos.data?.find((r) => r.id === repoId) ?? repos.data?.[0];
  const parent = picked ?? parentOf(open?.path);
  const [error, setError] = useState('');
  const job = useClone();
  const clone = useMutation({
    mutationFn: () => {
      const p = api.cloneRepo(url.trim(), parent.trim());
      // The core has the job by now: start following it.
      setTimeout(() => void queryClient.invalidateQueries({ queryKey: qk.clone }), 150);
      return p;
    },
    onSuccess: async (repo) => {
      await queryClient.invalidateQueries({ queryKey: qk.repos });
      setRepo(repo.id);
      toast(t(`Cloned ${repo.name}`, `clone ${repo.name} แล้ว`));
      onDone?.();
    },
    onError: (e) =>
      setError(
        e instanceof ApiFailure && e.message !== e.code
          ? e.message
          : t('Couldn’t clone the repo', 'clone repo ไม่ได้'),
      ),
    onSettled: () => queryClient.invalidateQueries({ queryKey: qk.clone }),
  });
  const submit = (e: FormEvent) => {
    e.preventDefault();
    setError('');
    if (url.trim() && parent.trim()) clone.mutate();
  };

  const running = job.data;
  if (running || clone.isPending)
    return (
      <div className="clone" role="status" data-testid="cloning">
        <div className="row" style={{ justifyContent: 'space-between', gap: 8 }}>
          <span>
            {t('Cloning', 'กำลัง clone')} <b className="mono">{running?.name}</b>
            <span className="muted">
              {' '}
              · {running?.step || t('Connecting…', 'กำลังเชื่อมต่อ…')}
              {running?.percent != null && ` ${running.percent}%`}
            </span>
          </span>
          <Button size="sm" onClick={() => void api.stopClone()}>
            {t('Stop', 'หยุด')}
          </Button>
        </div>
        <progress
          aria-label={t('Clone progress', 'ความคืบหน้า')}
          max={100}
          value={running?.percent ?? undefined}
        />
      </div>
    );

  return (
    <form onSubmit={submit} className="clone">
      <Input
        aria-label={t('Repo URL', 'URL ของ repo')}
        className="mono"
        placeholder="https://github.com/owner/repo"
        value={url}
        onChange={(e) => setUrl(e.target.value)}
        spellCheck={false}
        autoFocus
      />
      <div className="row" style={{ gap: 8 }}>
        <Input
          aria-label={t('Put it in', 'เก็บไว้ใน')}
          className="mono"
          placeholder={t('Folder to put it in', 'โฟลเดอร์ที่จะเก็บ')}
          value={parent}
          onChange={(e) => setPicked(e.target.value)}
          spellCheck={false}
        />
        <FolderButton onPick={setPicked} />
      </div>
      {error && (
        <div role="alert" className="clone-err">
          {error}
        </div>
      )}
      <div className="row" style={{ justifyContent: 'space-between', gap: 8 }}>
        <span className="hint">
          {t(
            'A new folder named after the repo is made there. Private repos use the git or GitHub CLI sign-in of this computer',
            'จะสร้างโฟลเดอร์ใหม่ตามชื่อ repo ส่วน repo ส่วนตัวใช้ login ของ git หรือ GitHub CLI ในเครื่องนี้',
          )}
        </span>
        <Button type="submit" variant="primary" disabled={!url.trim() || !parent.trim()}>
          Clone
        </Button>
      </div>
    </form>
  );
}
