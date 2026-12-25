import { useState, type FormEvent } from 'react';
import { useMutation } from '@tanstack/react-query';
import { t } from '@devhub/shared';
import { Button, Input, Segmented } from '@devhub/ui';
import { ApiFailure, api } from '../../lib/api';
import { FolderButton } from '../../lib/FolderButton';
import { queryClient, qk } from '../../lib/query';
import { toast } from '../../stores/toast';
import { useGit } from './store';
import { CloneForm, useClone } from './CloneForm';

/** A folder that is already on this computer, or a clone from a URL. */
export function AddRepoForm({ onDone }: { onDone?: () => void }) {
  const cloning = !!useClone().data;
  const [from, setFrom] = useState<'folder' | 'url'>('folder');
  const tab = cloning ? 'url' : from;
  return (
    <div className="add-repo">
      <Segmented
        label={t('Add from', 'เพิ่มจาก')}
        options={[
          { value: 'folder', label: t('On this computer', 'ในเครื่องนี้') },
          { value: 'url', label: t('Clone from URL', 'Clone จาก URL') },
        ]}
        value={tab}
        onChange={setFrom}
      />
      {tab === 'url' ? <CloneForm onDone={onDone} /> : <FolderForm onDone={onDone} />}
    </div>
  );
}

/** Choose a folder in the system's window, or paste its path. */
function FolderForm({ onDone }: { onDone?: () => void }) {
  const [path, setPath] = useState('');
  const setRepo = useGit((s) => s.setRepo);
  const add = useMutation({
    mutationFn: (p: string) => api.addRepo(p),
    onSuccess: async (repo) => {
      await queryClient.invalidateQueries({ queryKey: qk.repos });
      setRepo(repo.id);
      setPath('');
      toast(t(`Added ${repo.name}`, `เพิ่ม ${repo.name} แล้ว`));
      onDone?.();
    },
    onError: (err) =>
      toast(
        err instanceof ApiFailure && err.message !== err.code
          ? err.message
          : t('Couldn’t add the repo', 'เพิ่ม repo ไม่ได้'),
        'bad',
      ),
  });
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (path.trim()) add.mutate(path.trim());
  };
  return (
    <form onSubmit={submit} className="row" style={{ gap: 8 }}>
      <FolderButton variant="primary" disabled={add.isPending} onPick={(p) => add.mutate(p)} />
      <Input
        aria-label={t('Repo path', 'path ของ repo')}
        className="mono"
        placeholder={t('or paste its path', 'หรือวาง path')}
        value={path}
        onChange={(e) => setPath(e.target.value)}
        autoFocus
      />
      <Button type="submit" disabled={add.isPending || !path.trim()}>
        {t('Add repo', 'เพิ่ม repo')}
      </Button>
    </form>
  );
}
