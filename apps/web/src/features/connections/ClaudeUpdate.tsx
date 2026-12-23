import { useMutation, useQuery } from '@tanstack/react-query';
import { Button, Spinner } from '@devhub/ui';
import { relativeTime, t, type ClaudeUpdateStatus } from '@devhub/shared';
import { api, ApiFailure } from '../../lib/api';
import { queryClient, qk } from '../../lib/query';
import { toast } from '../../stores/toast';

/** One line on how Claude Code's version stands. */
export function updateText(s: ClaudeUpdateStatus): string {
  const when = s.at ? ` · ${relativeTime(Date.parse(s.at) / 1000)}` : '';
  switch (s.state) {
    case 'running':
      return t('Checking for a new version…', 'กำลังตรวจหาเวอร์ชันใหม่…');
    case 'current':
      return t('Up to date', 'เป็นเวอร์ชันล่าสุด') + when;
    case 'updated':
      return t(`Updated from ${s.from}`, `อัปเดตจาก ${s.from} แล้ว`) + when;
    case 'failed':
      return t(`Could not update: ${s.message}`, `อัปเดตไม่สำเร็จ: ${s.message}`) + when;
    default:
      return t('Not checked yet', 'ยังไม่ได้ตรวจ');
  }
}

/** Claude Code's version on this machine, the auto-update switch and "Update now". */
export function ClaudeUpdate() {
  const status = useQuery({ queryKey: qk.claudeUpdate, queryFn: api.claudeUpdate });
  const settings = useQuery({ queryKey: qk.settings, queryFn: api.settings });
  const fail = (err: unknown) =>
    toast(err instanceof ApiFailure ? err.message : t('Could not save', 'บันทึกไม่สำเร็จ'), 'bad');
  const auto = useMutation({
    mutationFn: (claudeUpdate: boolean) => api.patchSettings({ claudeUpdate }),
    onSuccess: (s) => queryClient.setQueryData(qk.settings, s),
    onError: fail,
  });
  const now = useMutation({ mutationFn: api.updateClaude, onError: fail });
  const s = status.data;
  if (!s || !settings.data) return null;
  const running = s.state === 'running' || now.isPending;
  return (
    <div className="claude-update" data-testid="claude-update" data-state={s.state}>
      <div className="row">
        <div style={{ flex: 1, minWidth: 0 }}>
          <b>Claude Code {s.version ?? ''}</b>
          <div className="hint" role="status">
            {updateText(s)}
          </div>
        </div>
        <Button size="sm" disabled={running} onClick={() => now.mutate()}>
          {running && <Spinner />}
          {t('Update now', 'อัปเดตเลย')}
        </Button>
      </div>
      <label className="row hint">
        <input
          type="checkbox"
          checked={settings.data.claudeUpdate}
          disabled={auto.isPending}
          onChange={(e) => auto.mutate(e.target.checked)}
        />
        {t('Update by itself when DevHub starts', 'อัปเดตเองเมื่อเปิด DevHub')}
      </label>
    </div>
  );
}
