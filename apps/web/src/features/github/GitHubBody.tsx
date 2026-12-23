import { useMutation } from '@tanstack/react-query';
import { t } from '@devhub/shared';
import { Icon, Spinner } from '@devhub/ui';
import { ApiFailure, api } from '../../lib/api';
import { queryClient, qk } from '../../lib/query';
import { toast } from '../../stores/toast';
import { ghKey, useGitHub } from './queries';

const isMac = /Mac/.test(navigator.platform);

/** Connections card body: sign in with the gh CLI login already on this machine. */
export function GitHubBody({ on, account }: { on: boolean; account: string | null }) {
  const q = useGitHub();
  const connect = useMutation({
    mutationFn: api.github.connect,
    onSuccess: (s) => {
      queryClient.setQueryData(ghKey, s);
      void queryClient.invalidateQueries({ queryKey: qk.connections });
      toast(t(`GitHub connected (${s.account})`, `เชื่อม GitHub แล้ว (${s.account})`));
    },
    onError: (err) => {
      void queryClient.invalidateQueries({ queryKey: ghKey });
      toast(
        err instanceof ApiFailure
          ? err.message
          : t('Couldn’t connect GitHub', 'เชื่อม GitHub ไม่สำเร็จ'),
        'bad',
        6000,
      );
    },
  });

  if (on)
    return (
      <div className="acct">
        <div className="av" style={{ background: '#24292f' }}>
          <Icon name="git" size={14} />
        </div>
        <div>
          <b>{account ?? 'GitHub'}</b>
          <div className="hint">
            {t(
              'Uses the GitHub CLI (gh) login on this machine · PR/CI status',
              'ใช้ login ของ GitHub CLI (gh) ในเครื่อง · ดูสถานะ PR/CI',
            )}
          </div>
        </div>
        <span className="ok">✓</span>
      </div>
    );

  const s = q.data;
  return (
    <>
      <button
        className="signin"
        onClick={() => connect.mutate()}
        disabled={connect.isPending}
        data-testid="github-connect"
      >
        {connect.isPending ? <Spinner /> : <Icon name="git" />}
        Sign in with GitHub
      </button>
      {s?.error && (
        <div className="status-bad" style={{ fontSize: 'var(--fs-sm)' }}>
          {s.error}
        </div>
      )}
      <div className="hint" style={{ textAlign: 'center' }}>
        {s && !s.ghInstalled ? (
          <>
            {t('Needs the GitHub CLI: run', 'ต้องมี GitHub CLI: รัน')}{' '}
            <code>{isMac ? 'brew install gh' : 'winget install GitHub.cli'}</code>{' '}
            {t('then', 'แล้ว')} <code>gh auth login</code>{' '}
            {t('in a terminal first', 'ใน terminal ก่อน')}
          </>
        ) : (
          <>
            {t(
              'Uses the GitHub CLI (gh) login already on this machine · the app stores no token',
              'ใช้ login ของ GitHub CLI (gh) ที่มีในเครื่องอยู่แล้ว · แอปไม่เก็บ token',
            )}
          </>
        )}
      </div>
    </>
  );
}
