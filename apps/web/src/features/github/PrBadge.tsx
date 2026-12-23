import { t, type PullInfo } from '@devhub/shared';

const CHECK: Record<string, { mark: string; cls: string; text: () => string }> = {
  SUCCESS: { mark: '✓', cls: 'ok', text: () => t('CI passed', 'CI ผ่าน') },
  FAILURE: { mark: '✗', cls: 'bad', text: () => t('CI failed', 'CI ไม่ผ่าน') },
  ERROR: { mark: '✗', cls: 'bad', text: () => 'CI error' },
  PENDING: { mark: '●', cls: 'wait', text: () => t('CI running', 'CI กำลังรัน') },
  EXPECTED: { mark: '●', cls: 'wait', text: () => t('Waiting for CI', 'รอ CI') },
};
const STATE = (s: PullInfo['state']): string =>
  s === 'OPEN'
    ? t('open', 'เปิดอยู่')
    : s === 'MERGED'
      ? t('merged', 'merge แล้ว')
      : t('closed', 'ปิดแล้ว');

/** "#12 ✓" — opens the PR on GitHub (system browser in the desktop app). */
export function PrBadge({ pr }: { pr: PullInfo }) {
  const c = pr.checks ? CHECK[pr.checks] : undefined;
  const title = [
    `PR #${pr.number}: ${pr.title}`,
    `${pr.draft ? 'draft · ' : ''}${STATE(pr.state)}`,
    c?.text(),
    pr.review === 'APPROVED'
      ? t('approved', 'approve แล้ว')
      : pr.review === 'CHANGES_REQUESTED'
        ? t('changes requested', 'ขอให้แก้')
        : null,
  ]
    .filter(Boolean)
    .join(' · ');
  return (
    <span
      role="link"
      tabIndex={0}
      className={`pr-badge ${pr.state.toLowerCase()}${pr.draft ? ' draft' : ''}`}
      title={title}
      data-testid={`pr-${pr.number}`}
      onClick={(e) => {
        e.stopPropagation();
        window.open(pr.url, '_blank', 'noopener,noreferrer');
      }}
      onKeyDown={(e) => {
        if (e.key === 'Enter') {
          e.stopPropagation();
          window.open(pr.url, '_blank', 'noopener,noreferrer');
        }
      }}
    >
      #{pr.number}
      {c && pr.state === 'OPEN' && <span className={`ci ${c.cls}`}>{c.mark}</span>}
    </span>
  );
}
