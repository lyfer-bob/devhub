import { useMemo, useRef } from 'react';
import * as Dialog from '@radix-ui/react-dialog';
import { useQuery } from '@tanstack/react-query';
import { useVirtualizer } from '@tanstack/react-virtual';
import { Segmented, Spinner } from '@devhub/ui';
import { count, relativeTime, t, type BlameResult } from '@devhub/shared';
import { api } from '../../lib/api';
import { qk } from '../../lib/query';
import { useGit } from './store';

const BLAME_ROW = 20;

function BlameView({ data, onPick }: { data: BlameResult; onPick: (sha: string) => void }) {
  const parent = useRef<HTMLDivElement>(null);
  const v = useVirtualizer({
    count: data.lines.length,
    getScrollElement: () => parent.current,
    estimateSize: () => BLAME_ROW,
    overscan: 30,
  });
  return (
    <div ref={parent} style={{ flex: 1, overflow: 'auto', minHeight: 0 }} data-testid="blame">
      <div style={{ height: v.getTotalSize(), position: 'relative', minWidth: 'max-content' }}>
        {v.getVirtualItems().map((it) => {
          const [sha, , text] = data.lines[it.index]!;
          const first = it.index === 0 || data.lines[it.index - 1]![0] !== sha;
          const c = data.commits[sha];
          return (
            <div
              key={it.index}
              className={`blame-row${first ? ' first' : ''}`}
              style={{ top: it.start }}
            >
              <span className="who" title={c?.summary} onClick={() => onPick(sha)}>
                {first && c ? `${sha.slice(0, 7)} ${c.author} · ${relativeTime(c.time)}` : ''}
              </span>
              <span className="n">{it.index + 1}</span>
              <span className="c">{text}</span>
            </div>
          );
        })}
      </div>
    </div>
  );
}

/** File history and blame for one file, opened from a diff header. */
export function FileViewDialog({ repoId }: { repoId: number }) {
  const { fileView, openFile, select } = useGit();
  const open = !!fileView;
  const history = useQuery({
    queryKey: qk.git(repoId, 'file-history', fileView?.rev ?? null, fileView?.path ?? null),
    queryFn: () => api.fileHistory(repoId, fileView!.rev, fileView!.path),
    enabled: open && fileView.tab === 'history',
  });
  const blame = useQuery({
    queryKey: qk.git(repoId, 'blame', fileView?.rev ?? null, fileView?.path ?? null),
    queryFn: () => api.blame(repoId, fileView!.rev, fileView!.path),
    enabled: open && fileView.tab === 'blame',
    staleTime: Infinity,
  });
  const pick = (sha: string) => {
    select(sha, true);
    openFile(null);
  };
  const authors = useMemo(
    () => new Set(history.data?.map((h) => h.commit[2])).size,
    [history.data],
  );

  return (
    <Dialog.Root open={open} onOpenChange={(o) => !o && openFile(null)}>
      <Dialog.Portal>
        <Dialog.Overlay className="overlay" />
        <Dialog.Content
          className="dialog-wide"
          aria-describedby={undefined}
          data-testid="file-view"
        >
          <div className="card-h">
            <Dialog.Title
              className="mono"
              style={{
                fontSize: 'var(--fs-base)',
                overflow: 'hidden',
                textOverflow: 'ellipsis',
                whiteSpace: 'nowrap',
              }}
            >
              {fileView?.path}
            </Dialog.Title>
            <span className="sub mono">@ {fileView?.rev.slice(0, 7)}</span>
            <div style={{ marginLeft: 'auto' }}>
              {fileView && (
                <Segmented
                  label={t('File view', 'มุมมองไฟล์')}
                  value={fileView.tab}
                  onChange={(tab) => openFile({ ...fileView, tab })}
                  options={[
                    { value: 'history', label: 'History' },
                    { value: 'blame', label: 'Blame' },
                  ]}
                />
              )}
            </div>
            <Dialog.Close className="btn ghost sm" aria-label={t('Close', 'ปิด')}>
              ✕
            </Dialog.Close>
          </div>
          {fileView?.tab === 'history' &&
            (history.data ? (
              <div style={{ flex: 1, overflow: 'auto' }} data-testid="file-history">
                <div className="hint" style={{ padding: '8px 14px' }}>
                  {t(
                    `${count(history.data.length, 'commit')} · ${count(authors, 'author')}`,
                    `${history.data.length} commit · ${authors} คน`,
                  )}
                </div>
                {history.data.map((h) => (
                  <button
                    key={h.commit[0]}
                    className="commit flat"
                    style={{
                      position: 'static',
                      width: '100%',
                      border: 0,
                      background: 'none',
                      textAlign: 'left',
                    }}
                    onClick={() => pick(h.commit[0])}
                  >
                    <span className="msg">
                      <span className="mono muted">{h.commit[0].slice(0, 7)}</span>
                      <span>{h.commit[4]}</span>
                    </span>
                    <span className="meta">
                      {h.path !== fileView.path ? <span className="mono">{h.path} · </span> : null}
                      {h.commit[2]} · {relativeTime(h.commit[3])}
                    </span>
                  </button>
                ))}
              </div>
            ) : history.isError ? (
              <div className="fdiff-note">{t('Couldn’t load history', 'โหลด history ไม่ได้')}</div>
            ) : (
              <div className="fdiff-note wait">
                <Spinner /> {t('Loading…', 'กำลังโหลด…')}
              </div>
            ))}
          {fileView?.tab === 'blame' &&
            (blame.data ? (
              blame.data.tooLarge ? (
                <div className="fdiff-note">
                  {t('File too large for blame', 'ไฟล์ใหญ่เกินไปสำหรับ blame')}
                </div>
              ) : (
                <BlameView data={blame.data} onPick={pick} />
              )
            ) : blame.isError ? (
              <div className="fdiff-note">
                {t(
                  'Couldn’t blame (the file may not exist in this commit)',
                  'blame ไม่ได้ (ไฟล์อาจไม่มีใน commit นี้)',
                )}
              </div>
            ) : (
              <div className="fdiff-note wait">
                <Spinner /> {t('Loading…', 'กำลังโหลด…')}
              </div>
            ))}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
