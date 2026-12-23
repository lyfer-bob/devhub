import { useNavigate } from '@tanstack/react-router';
import { PAGES, t } from '@devhub/shared';
import { Button, EmptyState, Icon } from '@devhub/ui';
import { ApiFailure } from '../../lib/api';

export const TASKS_PATH = PAGES.find((p) => p.id === 'tasks')!.path;

export function NotMapped() {
  const navigate = useNavigate();
  return (
    <EmptyState
      icon={<Icon name="dash" size={22} />}
      title={t('No task data from Notion yet', 'ยังไม่มีข้อมูลงานจาก Notion')}
    >
      <p>
        {t(
          'Connect Notion, then pick your task database on the Tasks page (and the leave / OT databases, if you have them)',
          'เชื่อม Notion แล้วเลือก database ของงานในหน้า Tasks (ถ้ามี database ลา / OT ให้เลือกด้วย)',
        )}
      </p>
      <Button variant="primary" onClick={() => void navigate({ to: TASKS_PATH })}>
        {t('Go to Tasks', 'ไปหน้า Tasks')}
      </Button>
    </EmptyState>
  );
}

export const notMapped = (e: unknown) => e instanceof ApiFailure && e.status === 404;
