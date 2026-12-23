import { useMemo, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { count, t } from '@devhub/shared';
import { Button, Spinner } from '@devhub/ui';
import { api } from '../../lib/api';
import { qk } from '../../lib/query';
import { CommitList } from './CommitList';
import { DiffList, FileList, useFilePick } from './DiffList';
import { DiffToolbar } from './DiffToolbar';
import { useRefs } from './queries';
import { refsBySha } from './refs';
import { useGit } from './store';

/** Middle column when comparing: commits on head that base lacks. */
export function CompareCommits({ repoId }: { repoId: number }) {
  const { compare, setCompare, selected, select, cols } = useGit();
  const refs = useRefs(repoId);
  const bySha = useMemo(() => refsBySha(refs.data), [refs.data]);
  const q = useCompare(repoId);
  if (!compare) return null;
  return (
    <div className="card git-col" data-testid="compare-panel">
      <div className="card-h">
        <span
          className="mono"
          style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}
        >
          {compare.base} … {compare.head}
        </span>
        <span className="sub">
          {q.data
            ? t(
                `${count(q.data.commits.length, 'new commit')} · ${count(q.data.files.length, 'file')}${q.data.behind ? ` · ${q.data.behind} behind` : ''}`,
                `${q.data.commits.length} commit ใหม่ · ${q.data.files.length} ไฟล์${q.data.behind ? ` · ตามหลัง ${q.data.behind}` : ''}`,
              )
            : ''}
        </span>
        {q.isLoading && <Spinner />}
        <Button
          size="sm"
          variant="ghost"
          style={{ marginLeft: 'auto' }}
          onClick={() => setCompare(null)}
        >
          {t('Close', 'ปิด')}
        </Button>
      </div>
      {q.isError && (
        <div className="fdiff-note">
          {t('Couldn’t compare:', 'เทียบไม่ได้:')} {(q.error as Error).message}
        </div>
      )}
      {q.data && !q.data.mergeBase && (
        <div className="fdiff-note">
          {t(
            'No common ancestor (merge base) · diffing directly',
            'ไม่มีจุดร่วม (merge base) · diff เทียบตรง ๆ',
          )}
        </div>
      )}
      {q.data && q.data.commits.length === 0 ? (
        <div className="fdiff-note">
          {t(
            `${compare.head} has no commits that ${compare.base} lacks`,
            `${compare.head} ไม่มี commit ที่ ${compare.base} ยังไม่มี`,
          )}
        </div>
      ) : (
        <CommitList
          label={t('Compared commits', 'commit ที่เทียบ')}
          commits={q.data?.commits ?? []}
          graphWidth={0}
          refsBySha={bySha}
          selected={selected}
          cols={cols}
          onSelect={(sha) => select(sha)}
        />
      )}
    </div>
  );
}

function useCompare(repoId: number) {
  const compare = useGit((s) => s.compare);
  return useQuery({
    queryKey: qk.git(repoId, 'compare', compare?.base ?? null, compare?.head ?? null),
    queryFn: () => api.compare(repoId, compare!.base, compare!.head),
    enabled: !!compare,
  });
}

/** Right column when comparing with nothing selected: the combined diff merge-base..head. */
export function CompareDiff({ repoId }: { repoId: number }) {
  const q = useCompare(repoId);
  const [scroller, setScroller] = useState<HTMLDivElement | null>(null);
  const files = useMemo(() => q.data?.files ?? [], [q.data]);
  const pick = useFilePick(files, `${q.data?.base}..${q.data?.head}`, scroller);
  if (!q.data)
    return (
      <div className="card git-col fdiff-note wait">
        <Spinner /> {t('Comparing…', 'กำลังเทียบ…')}
      </div>
    );
  const d = q.data;
  return (
    <div className="card git-col" data-testid="compare-diff">
      <div className="scroll" ref={setScroller}>
        <div className="card-b" style={{ borderBottom: '1px solid var(--border)' }}>
          <div style={{ fontWeight: 600 }}>{t('All changes', 'การเปลี่ยนแปลงทั้งหมด')}</div>
          <div className="hint">
            {t(
              `diff from common ancestor ${d.mergeBase?.slice(0, 7) ?? '—'} to ${d.head.slice(0, 7)}`,
              `diff จากจุดร่วม ${d.mergeBase?.slice(0, 7) ?? '—'} ถึง ${d.head.slice(0, 7)}`,
            )}
          </div>
        </div>
        <FileList files={d.files} onPick={pick.pick} selected={pick.only} />
        {d.truncated && (
          <div className="fdiff-note">
            {t('Showing part only (too many)', 'แสดงแค่บางส่วน (มีมากเกินไป)')}
          </div>
        )}
        <DiffToolbar
          count={d.files.length}
          pick={pick.only ? { ...pick, path: pick.only } : null}
        />
        <DiffList
          repoId={repoId}
          from={d.mergeBase ?? d.base}
          to={d.head}
          files={pick.shown}
          root={scroller}
        />
      </div>
    </div>
  );
}
