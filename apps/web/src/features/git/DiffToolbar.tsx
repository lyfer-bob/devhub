import { count as plural, t } from '@devhub/shared';
import { Button, Segmented } from '@devhub/ui';
import { useGit } from './store';

export function DiffToolbar({
  count,
  pick,
}: {
  count: number;
  /** Set when one file is shown on its own. */
  pick?: { index: number; path: string; all: () => void; step: (d: 1 | -1) => void } | null;
}) {
  const { diffMode, setDiffMode, wide, toggleWide } = useGit();
  return (
    <div className="row between diff-toolbar" style={{ padding: '10px 14px' }} data-diff-toolbar>
      {pick ? (
        <div className="row" style={{ gap: 4, minWidth: 0 }}>
          <Button
            size="sm"
            variant="ghost"
            aria-label={t('Previous file', 'ไฟล์ก่อนหน้า')}
            disabled={pick.index <= 0}
            onClick={() => pick.step(-1)}
          >
            ↑
          </Button>
          <Button
            size="sm"
            variant="ghost"
            aria-label={t('Next file', 'ไฟล์ถัดไป')}
            disabled={pick.index >= count - 1}
            onClick={() => pick.step(1)}
          >
            ↓
          </Button>
          <span className="hint num" data-testid="file-pick-pos">
            {t('File', 'ไฟล์')} {pick.index + 1}/{count.toLocaleString()}
          </span>
          <Button size="sm" variant="ghost" onClick={pick.all} data-testid="file-pick-all">
            {t('All files', 'ดูทุกไฟล์')}
          </Button>
        </div>
      ) : (
        <span className="hint num">
          {t(
            `${plural(count, 'file')} · click a file name to see it on its own`,
            `${count.toLocaleString()} ไฟล์ · กดชื่อไฟล์เพื่อดูทีละไฟล์`,
          )}
        </span>
      )}
      <div className="row">
        <Segmented
          label={t('Diff layout', 'รูปแบบ diff')}
          value={diffMode}
          onChange={setDiffMode}
          options={[
            { value: 'split', label: 'Split' },
            { value: 'unified', label: 'Unified' },
          ]}
        />
        <Button size="sm" variant="ghost" onClick={toggleWide} aria-pressed={wide}>
          {wide ? t('Narrow', 'ย่อ') : t('Widen', 'ขยาย')}
        </Button>
      </div>
    </div>
  );
}
