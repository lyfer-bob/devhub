import { useState } from 'react';
import { t } from '@devhub/shared';
import { Button } from '@devhub/ui';
import { errMsg } from '../features/claude/util';
import { toast } from '../stores/toast';
import { api } from './api';

/** Opens the system's folder window, so nobody has to type a path. */
export function FolderButton({
  onPick,
  disabled,
  variant,
}: {
  onPick: (path: string) => void;
  disabled?: boolean;
  variant?: 'primary';
}) {
  const [open, setOpen] = useState(false);
  const pick = async () => {
    setOpen(true);
    try {
      const { path } = await api.pickFolder();
      if (path) onPick(path);
    } catch (e) {
      toast(errMsg(e), 'bad');
    } finally {
      setOpen(false);
    }
  };
  return (
    <Button variant={variant} disabled={disabled || open} onClick={() => void pick()}>
      {t('Choose folder…', 'เลือกโฟลเดอร์…')}
    </Button>
  );
}
