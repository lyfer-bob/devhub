import { useMutation } from '@tanstack/react-query';
import { t, type ClaudeProject } from '@devhub/shared';
import { Button } from '@devhub/ui';
import { api } from '../../lib/api';
import { queryClient } from '../../lib/query';
import { toast } from '../../stores/toast';
import { ck } from './Sidebar';
import { errMsg } from './util';

/** Asked once per folder that brings its own Claude Code settings, before Claude starts there. */
export function TrustCard({ project }: { project: ClaudeProject }) {
  const trust = useMutation({
    mutationFn: () => api.claude.trustProject(project.id),
    onSuccess: (p) =>
      queryClient.setQueryData<ClaudeProject[]>(ck.projects, (all) =>
        all?.map((x) => (x.id === p.id ? p : x)),
      ),
    onError: (e) => toast(errMsg(e), 'bad'),
  });
  return (
    <div className="composer">
      <div
        className="approve"
        data-testid="trust"
        role="group"
        aria-label={t('Trust this folder', 'เชื่อถือโฟลเดอร์นี้')}
        style={{ marginTop: 0 }}
      >
        <div className="approve-h">⚠ {t('Do you trust this folder?', 'เชื่อถือโฟลเดอร์นี้ไหม')}</div>
        <div style={{ padding: '10px 12px' }}>
          {t(
            'It brings its own settings that can run programs on this computer as soon as Claude starts:',
            'โฟลเดอร์นี้มีการตั้งค่าของตัวเอง ซึ่งสั่งรันโปรแกรมในเครื่องได้ทันทีที่ Claude เริ่มทำงาน:',
          )}{' '}
          <span className="mono">{project.untrusted.join(', ')}</span>
          <p className="muted" style={{ margin: '6px 0 0' }}>
            {t(
              'Say yes only if you know who made it. DevHub asks once per folder.',
              'กดเชื่อถือเฉพาะเมื่อรู้ว่าใครเป็นคนทำ DevHub จะถามครั้งเดียวต่อโฟลเดอร์',
            )}
          </p>
        </div>
        <div className="approve-f">
          <Button
            size="sm"
            variant="green"
            disabled={trust.isPending}
            onClick={() => trust.mutate()}
          >
            {t('Trust this folder', 'เชื่อถือโฟลเดอร์นี้')}
          </Button>
        </div>
      </div>
    </div>
  );
}
