import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { Button, Card } from '@devhub/ui';
import { t } from '@devhub/shared';
import { api } from '../../lib/api';

/** The optional `.env` settings file: where it lives, what was used, what was refused.
 * Shows key names only; values never leave the core. */
export function EnvFileCard() {
  const qc = useQueryClient();
  const { data } = useQuery({ queryKey: ['envFile'], queryFn: api.envFile });
  const reload = useMutation({
    mutationFn: api.reloadEnvFile,
    onSuccess: (r) => {
      qc.setQueryData(['envFile'], r);
      void qc.invalidateQueries({ queryKey: ['dashboard'] });
    },
  });
  if (!data) return null;
  return (
    <Card className="mt" style={{ padding: 14 }} data-testid="env-file">
      <div style={{ display: 'flex', alignItems: 'center', gap: 12 }}>
        <div style={{ flex: 1 }}>
          <div style={{ fontWeight: 600 }}>{t('Settings file (.env)', 'ไฟล์ตั้งค่า .env')}</div>
          <div className="hint" style={{ marginTop: 4 }}>
            {data.found ? t('Using', 'ใช้ไฟล์') : t('No file yet (optional)', 'ยังไม่มีไฟล์ (ไม่บังคับ)')}{' '}
            <code>{data.path}</code> ·{' '}
            {t(
              'For plain settings only. Never put tokens here (tokens live in the keychain)',
              'เก็บได้แค่ค่าตั้งค่าทั่วไป ห้ามใส่ token (token อยู่ใน Keychain)',
            )}
          </div>
        </div>
        <Button onClick={() => reload.mutate()} disabled={reload.isPending}>
          {t('Reload', 'โหลดใหม่')}
        </Button>
      </div>
      {data.applied.length > 0 && (
        <div className="hint mt" data-testid="env-applied">
          {t('Applied:', 'ใช้ค่า:')} {data.applied.join(', ')}
        </div>
      )}
      {data.problems.length > 0 && (
        <ul className="mt" data-testid="env-problems" style={{ color: 'var(--danger, #d33)' }}>
          {data.problems.map((p, i) => (
            <li key={i}>
              <code>{p.key}</code> — {p.reason}
            </li>
          ))}
        </ul>
      )}
      <details className="mt">
        <summary className="hint">{t('Supported keys', 'key ที่รองรับ')}</summary>
        <ul>
          {data.keys.map((k) => (
            <li key={k.key}>
              <code>{k.key}</code> — {k.about}
            </li>
          ))}
        </ul>
      </details>
    </Card>
  );
}
