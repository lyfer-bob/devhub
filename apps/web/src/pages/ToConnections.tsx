import { useNavigate } from '@tanstack/react-router';
import { PAGES, t } from '@devhub/shared';
import { Button } from '@devhub/ui';

const PATH = PAGES.find((p) => p.id === 'connections')!.path;

/** The next step on a page whose service is not connected. */
export function ToConnections() {
  const navigate = useNavigate();
  return (
    <Button variant="primary" onClick={() => void navigate({ to: PATH })}>
      {t('Go to Connections', 'ไปหน้า Connections')}
    </Button>
  );
}
