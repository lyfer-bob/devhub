import { useEffect, useState, type FormEvent } from 'react';
import * as Dialog from '@radix-ui/react-dialog';
import { Button, Input } from '@devhub/ui';
import { t, type GitRef } from '@devhub/shared';

export function CompareDialog({
  open,
  onOpenChange,
  refs,
  defaults,
  onCompare,
}: {
  open: boolean;
  onOpenChange: (o: boolean) => void;
  refs: GitRef[];
  defaults: { base: string; head: string };
  onCompare: (c: { base: string; head: string }) => void;
}) {
  const [base, setBase] = useState(defaults.base);
  const [head, setHead] = useState(defaults.head);
  useEffect(() => {
    if (open) {
      setBase(defaults.base);
      setHead(defaults.head);
    }
  }, [open, defaults.base, defaults.head]);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (base.trim() && head.trim()) onCompare({ base: base.trim(), head: head.trim() });
  };
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="overlay" />
        <Dialog.Content className="dialog-sm" aria-describedby={undefined}>
          <Dialog.Title style={{ fontSize: 'var(--fs-md)' }}>
            {t('Compare 2 branches / commits', 'เทียบ 2 branch / commit')}
          </Dialog.Title>
          <form onSubmit={submit} style={{ display: 'flex', flexDirection: 'column', gap: 10 }}>
            <datalist id="git-refs">
              {refs.map((r) => (
                <option key={`${r.kind}:${r.name}`} value={r.name} />
              ))}
            </datalist>
            <label>
              <span className="label">{t('Base (e.g. main)', 'Base (เช่น main)')}</span>
              <Input
                className="mono"
                list="git-refs"
                value={base}
                onChange={(e) => setBase(e.target.value)}
                aria-label="base"
              />
            </label>
            <label>
              <span className="label">
                {t(
                  'Head (what to check for differences from base)',
                  'Head (สิ่งที่จะดูว่าต่างจาก base อย่างไร)',
                )}
              </span>
              <Input
                className="mono"
                list="git-refs"
                value={head}
                onChange={(e) => setHead(e.target.value)}
                aria-label="head"
              />
            </label>
            <div className="hint">
              {t('A branch name, tag or SHA', 'ใส่ชื่อ branch, tag หรือ SHA ก็ได้')}
            </div>
            <div className="row" style={{ justifyContent: 'flex-end' }}>
              <Button type="submit" variant="primary">
                {t('Compare', 'เทียบ')}
              </Button>
            </div>
          </form>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
