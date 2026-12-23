import { useContext, useEffect, useState } from 'react';
import * as Dialog from '@radix-ui/react-dialog';
import { t, type Attachment } from '@devhub/shared';
import { Icon, Spinner } from '@devhub/ui';
import { api } from '../../lib/api';
import { MdLinks } from '../tasks/markdown';

/** The picture as a `blob:` URL (allowed by the CSP); null while loading or when it is gone. */
function useImage(f: Attachment) {
  const [url, setUrl] = useState<string | null>(null);
  useEffect(() => {
    if (!f.image) return;
    let alive = true;
    let made: string | null = null;
    api.claude.attachedImage(f.id).then(
      (b) => {
        if (!alive) return;
        made = URL.createObjectURL(b);
        setUrl(made);
      },
      () => {},
    );
    return () => {
      alive = false;
      if (made) URL.revokeObjectURL(made);
    };
  }, [f.id, f.image]);
  return url;
}

function Chip({ file, onRemove }: { file: Attachment; onRemove?: () => void }) {
  const url = useImage(file);
  const links = useContext(MdLinks);
  const [full, setFull] = useState(false);
  return (
    <div className="att" data-testid="attachment">
      <button
        type="button"
        className="att-open"
        title={file.name}
        onClick={() => (url ? setFull(true) : links?.file(file.path))}
      >
        {url ? <img src={url} alt="" /> : <Icon name="file" size={16} />}
        <span className="att-name">{file.name}</span>
      </button>
      {onRemove && (
        <button
          type="button"
          className="att-x"
          aria-label={t(`Remove ${file.name}`, `เอา ${file.name} ออก`)}
          onClick={onRemove}
        >
          ✕
        </button>
      )}
      {url && (
        <Dialog.Root open={full} onOpenChange={setFull}>
          <Dialog.Portal>
            <Dialog.Overlay className="overlay img-overlay" />
            <Dialog.Content
              className="img-full"
              aria-describedby={undefined}
              onClick={() => setFull(false)}
            >
              <Dialog.Title className="sr-only">{file.name}</Dialog.Title>
              <img src={url} alt={file.name} />
            </Dialog.Content>
          </Dialog.Portal>
        </Dialog.Root>
      )}
    </div>
  );
}

export function AttachedFiles({
  files,
  adding = false,
  onRemove,
}: {
  files: Attachment[];
  adding?: boolean;
  onRemove?: (f: Attachment) => void;
}) {
  return (
    <div className="atts">
      {files.map((f) => (
        <Chip key={f.id} file={f} {...(onRemove ? { onRemove: () => onRemove(f) } : {})} />
      ))}
      {adding && (
        <span className="att att-wait" role="status">
          <Spinner /> {t('Adding…', 'กำลังแนบ…')}
        </span>
      )}
    </div>
  );
}
