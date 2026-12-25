import { t } from '@devhub/shared';
import { EmptyState, Icon, Spinner } from '@devhub/ui';
import './git.css';
import { AddRepoForm } from './AddRepoForm';
import { CommitDetailPanel } from './CommitDetailPanel';
import { CompareCommits, CompareDiff } from './ComparePanel';
import { FileViewDialog } from './FileViewDialog';
import { HistoryPanel } from './HistoryPanel';
import { GitPanes } from './Panes';
import { RepoPanel } from './RepoPanel';
import { useRepos } from './queries';
import { useGit } from './store';
import { useGitLog } from './useGitLog';

function RepoView({ repoId }: { repoId: number }) {
  const log = useGitLog(repoId);
  const compare = useGit((s) => s.compare);
  const selected = useGit((s) => s.selected);
  return (
    <>
      <GitPanes
        left={<RepoPanel repoId={repoId} log={log} />}
        mid={
          compare ? <CompareCommits repoId={repoId} /> : <HistoryPanel repoId={repoId} log={log} />
        }
        right={
          compare && !selected ? (
            <CompareDiff repoId={repoId} />
          ) : (
            <CommitDetailPanel repoId={repoId} />
          )
        }
      />
      <FileViewDialog repoId={repoId} />
    </>
  );
}

export default function GitPage() {
  const repos = useRepos();
  const repoId = useGit((s) => s.repoId);
  const setRepo = useGit((s) => s.setRepo);

  let body;
  if (repos.isLoading) body = <Spinner />;
  else if (!repos.data?.length)
    body = (
      <EmptyState icon={<Icon name="git" />} title={t('No repos yet', 'ยังไม่มี repo')}>
        <p>
          {t(
            'Choose a git folder on this computer, or clone one from a URL, to see the history of every branch',
            'เลือกโฟลเดอร์ git ในเครื่องนี้ หรือ clone จาก URL เพื่อดู history ทุก branch',
          )}
        </p>
        <div style={{ width: 'min(520px, 100%)' }}>
          <AddRepoForm />
        </div>
      </EmptyState>
    );
  else {
    const current = repos.data.find((r) => r.id === repoId) ?? repos.data[0]!;
    if (current.id !== repoId) queueMicrotask(() => setRepo(current.id));
    body = <RepoView key={current.id} repoId={current.id} />;
  }
  return (
    <div className="page" data-testid="page-git">
      {body}
    </div>
  );
}
