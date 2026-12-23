import { useEffect, useRef, useState } from 'react';
import { t } from '@devhub/shared';
import * as Dialog from '@radix-ui/react-dialog';
import { api } from '../../lib/api';
import { errMsg } from '../claude/util';

/** Image types the core lets through (it sniffs the bytes; this is a second check). */
const RASTER = /^image\/(png|jpeg|gif|webp)$/;

/**
 * One image of a Notion page body. The core downloads it (only from Notion's file host) and
 * keeps it in memory; here it lives as a `blob:` URL (allowed by the CSP) that is revoked when
 * the drawer closes or shows another task. Loaded only when scrolled near.
 */
export function NotionImage({
  pageId,
  block,
  alt,
}: {
  pageId: string;
  block: string;
  alt: string;
}) {
  const ref = useRef<HTMLElement>(null);
  const [near, setNear] = useState(false);
  const [url, setUrl] = useState<string | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const [full, setFull] = useState(false);

  useEffect(() => {
    const el = ref.current;
    if (!el || typeof IntersectionObserver === 'undefined') {
      setNear(true);
      return;
    }
    const io = new IntersectionObserver(
      ([e]) => {
        if (e?.isIntersecting) {
          setNear(true);
          io.disconnect();
        }
      },
      { rootMargin: '400px 0px' },
    );
    io.observe(el);
    return () => io.disconnect();
  }, []);

  useEffect(() => {
    if (!near) return;
    let alive = true;
    let made: string | null = null;
    setFailed(null);
    api.tasks
      .image(pageId, block)
      .then((b) => {
        if (!alive) return;
        if (!RASTER.test(b.type)) throw new Error(t('Not an image file', 'ไม่ใช่ไฟล์รูป'));
        made = URL.createObjectURL(b);
        setUrl(made);
      })
      .catch((e: unknown) => alive && setFailed(errMsg(e)));
    return () => {
      alive = false;
      if (made) URL.revokeObjectURL(made);
      setUrl(null);
    };
  }, [near, pageId, block]);

  const label = alt || t('Image', 'รูปภาพ');
  return (
    <figure ref={ref} className="md-img" data-testid="task-image">
      {url ? (
        <button
          type="button"
          onClick={() => setFull(true)}
          aria-label={t(`View full image: ${label}`, `ดูรูปเต็ม: ${label}`)}
        >
          <img src={url} alt={label} decoding="async" />
        </button>
      ) : (
        <div className="md-img-wait">
          {failed
            ? t(`Could not load image — ${failed}`, `โหลดรูปไม่ได้ — ${failed}`)
            : t('Loading image…', 'กำลังโหลดรูป…')}
        </div>
      )}
      {alt && <figcaption>{alt}</figcaption>}
      {url && (
        <Dialog.Root open={full} onOpenChange={setFull}>
          <Dialog.Portal>
            <Dialog.Overlay className="overlay img-overlay" />
            <Dialog.Content
              className="img-full"
              aria-describedby={undefined}
              onClick={() => setFull(false)}
            >
              <Dialog.Title className="sr-only">{label}</Dialog.Title>
              <img src={url} alt={label} />
            </Dialog.Content>
          </Dialog.Portal>
        </Dialog.Root>
      )}
    </figure>
  );
}
