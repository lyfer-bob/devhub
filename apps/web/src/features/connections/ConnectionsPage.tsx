import { Button, Card, Progress, Spinner } from '@devhub/ui';
import { CONNECTION_IDS, t } from '@devhub/shared';
import { ConnectionCard } from './ConnectionCard';
import { EnvFileCard } from './EnvFileCard';
import { useConnectedCount, useConnections } from '../../shell/useConnections';
import { useUi } from '../../stores/ui';

export default function ConnectionsPage() {
  const { data, isLoading, isError } = useConnections();
  const count = useConnectedCount() ?? 0;
  const setWizard = useUi((s) => s.setWizard);
  const total = CONNECTION_IDS.length;

  return (
    <div className="page" data-testid="page-connections">
      <Card className="conn-top">
        <div style={{ flex: 1 }}>
          <div style={{ fontSize: 'var(--fs-lg)', fontWeight: 600 }}>
            {t('Connected', 'เชื่อมต่อแล้ว')}{' '}
            <span className="num" data-testid="conn-count">
              {count}
            </span>{' '}
            {t(`of ${total} services`, `จาก ${total} บริการ`)}
          </div>
          <div style={{ marginTop: 8, maxWidth: 420 }}>
            <Progress
              value={count / total}
              label={t('Connection progress', 'ความคืบหน้าการเชื่อมต่อ')}
            />
          </div>
          <div className="hint" style={{ marginTop: 8 }}>
            {t(
              "All tokens are kept in this computer's keychain (macOS Keychain / Windows Credential Manager) and never leave it",
              'token ทั้งหมดเก็บใน Keychain ของเครื่องนี้ (macOS Keychain / Windows Credential Manager) ไม่ถูกส่งออกจากเครื่อง',
            )}
          </div>
        </div>
        <Button variant="primary" onClick={() => setWizard(true)}>
          {t('Open setup wizard', 'เปิด Setup wizard')}
        </Button>
      </Card>
      {isLoading && (
        <div className="wait mt">
          <Spinner /> {t('Loading…', 'กำลังโหลด…')}
        </div>
      )}
      {isError && (
        <div className="hint mt">
          {t('Could not load the connection status', 'โหลดสถานะการเชื่อมต่อไม่ได้')}
        </div>
      )}
      <div className="conn-grid">
        {data?.map((c) => (
          <ConnectionCard key={c.id} c={c} />
        ))}
      </div>
      <EnvFileCard />
    </div>
  );
}
