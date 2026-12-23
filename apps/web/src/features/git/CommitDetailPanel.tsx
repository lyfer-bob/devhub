import { useMemo, useState } from 'react';
import { t } from '@devhub/shared';
import { Button, Spinner } from '@devhub/ui';
import { ago } from './refs';
import { toast } from '../../stores/toast';
import { DiffList, FileList, useFilePick } from './DiffList';
import { DiffToolbar } from './DiffToolbar';
import { useCommit } from './queries';
import { useGit } from './store';

export function CommitDetailPanel({ repoId }: { repoId: number }) {
  const selected = useGit((s) => s.selected);
  const select = useGit((s) => s.select);
  const { data: c, isLoading, isError } = useCommit(repoId, selected);
  const [scroller, setScroller] = useState<HTMLDivElement | null>(null);
  const files = useMemo(() => c?.files ?? [], [c]);
  const pick = useFilePick(files, c?.sha ?? '', scroller);

  if (!selected)
    return (
      <div className="card git-col fdiff-note">
        {t('Select a commit to see its details', 'เลือก commit เพื่อดูรายละเอียด')}
      </div>
    );
  if (isLoading)
    return (
      <div className="card git-col fdiff-note wait">
        <Spinner /> {t('Loading…', 'กำลังโหลด…')}
      </div>
    );
  if (isError || !c)
    return (
      <div className="card git-col fdiff-note">
        {t('Couldn’t load the commit', 'โหลด commit ไม่ได้')}
      </div>
    );

  const [title, ...rest] = c.message.split('\n');
  const body = rest.join('\n').trim();
  return (
    <div className="card git-col" data-testid="commit-detail">
      <div className="scroll" ref={setScroller}>
        <div className="card-b" style={{ borderBottom: '1px solid var(--border)' }}>
          <div style={{ fontWeight: 600, fontSize: 'var(--fs-md)', overflowWrap: 'anywhere' }}>
            {title}
          </div>
          {body && (
            <pre
              className="hint"
              style={{ whiteSpace: 'pre-wrap', fontFamily: 'inherit', marginTop: 6 }}
            >
              {body}
            </pre>
          )}
          <div className="muted row" style={{ marginTop: 6, flexWrap: 'wrap', gap: 6 }}>
            <button
              className="mono btn ghost sm"
              style={{ padding: '0 4px' }}
              title={t('Copy SHA', 'คัดลอก SHA')}
              onClick={() => {
                void navigator.clipboard?.writeText(c.sha);
                toast(t('SHA copied', 'คัดลอก SHA แล้ว'));
              }}
            >
              {c.sha.slice(0, 7)}
            </button>
            · {c.author} · {ago(c.authorTime)}
          </div>
          {c.parents.length > 0 && (
            <div className="hint row" style={{ marginTop: 4, gap: 4 }}>
              {c.parents.length > 1 ? t('merge of', 'merge ของ') : 'parent'}
              {c.parents.map((p) => (
                <Button
                  key={p}
                  size="sm"
                  variant="ghost"
                  className="mono"
                  style={{ padding: '0 4px' }}
                  onClick={() => select(p, true)}
                >
                  {p.slice(0, 7)}
                </Button>
              ))}
              {c.parents.length > 1 && (
                <span>· {t('diff against the first parent', 'diff เทียบ parent แรก')}</span>
              )}
            </div>
          )}
        </div>
        <FileList files={c.files} onPick={pick.pick} selected={pick.only} />
        {c.filesTruncated && (
          <div className="fdiff-note">
            {t(
              `Showing the first ${c.files.length.toLocaleString()} files only`,
              `แสดงแค่ ${c.files.length.toLocaleString()} ไฟล์แรก`,
            )}
          </div>
        )}
        <DiffToolbar
          count={c.files.length}
          pick={pick.only ? { ...pick, path: pick.only } : null}
        />
        <DiffList repoId={repoId} from={c.base} to={c.sha} files={pick.shown} root={scroller} />
      </div>
    </div>
  );
}
