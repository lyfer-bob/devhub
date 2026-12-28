import { useLayoutEffect, useRef, useState, type KeyboardEvent, type PointerEvent } from 'react';
import { t } from '@devhub/shared';
import { Button } from '@devhub/ui';
import * as Dialog from '@radix-ui/react-dialog';
import { fitScale, zoomStep } from './zoom';
import './markdown.css';

type Size = { w: number; h: number };
/** The point to keep in place while the size changes: where in the picture, where on screen. */
type Anchor = { fx: number; fy: number; x: number; y: number };

/**
 * A picture over the whole window: all of it at first, whatever its shape. A click on it (or + and
 * −) enlarges, then it scrolls and can be dragged. Esc, ✕ or a click beside it closes.
 */
function View({ url, label, onClose }: { url: string; label: string; onClose: () => void }) {
  const box = useRef<HTMLDivElement>(null);
  const img = useRef<HTMLImageElement>(null);
  const [natural, setNatural] = useState<Size | null>(null);
  const [room, setRoom] = useState<Size | null>(null);
  /** Screen pixels per picture pixel; null: as large as fits. */
  const [zoom, setZoom] = useState<number | null>(null);
  const anchor = useRef<Anchor | null>(null);
  const drag = useRef<{ x: number; y: number; left: number; top: number; moved: boolean } | null>(
    null,
  );

  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const measure = () => {
      const s = getComputedStyle(el);
      setRoom({
        w: el.offsetWidth - parseFloat(s.paddingLeft) - parseFloat(s.paddingRight),
        h: el.offsetHeight - parseFloat(s.paddingTop) - parseFloat(s.paddingBottom),
      });
    };
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const fit = natural && room ? fitScale(natural, room) : 1;
  const scale = zoom ?? fit;
  const large = zoom !== null && zoom > fit;

  useLayoutEffect(() => {
    const a = anchor.current;
    anchor.current = null;
    if (!a || !box.current || !img.current) return;
    const r = img.current.getBoundingClientRect();
    box.current.scrollLeft += r.left + a.fx * r.width - a.x;
    box.current.scrollTop += r.top + a.fy * r.height - a.y;
  }, [scale]);

  /** Without a point: keeps the middle of the window in place. */
  const zoomTo = (next: number, at?: { x: number; y: number }) => {
    const r = img.current?.getBoundingClientRect();
    const b = box.current?.getBoundingClientRect();
    if (!r || !b) return;
    const { x, y } = at ?? { x: b.left + b.width / 2, y: b.top + b.height / 2 };
    anchor.current = { fx: (x - r.left) / r.width, fy: (y - r.top) / r.height, x, y };
    setZoom(next <= fit ? null : next);
  };
  const step = (dir: 1 | -1) => zoomTo(zoomStep(scale, fit, dir));

  const onKey = (e: KeyboardEvent) => {
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    if (e.key === '+' || e.key === '=') step(1);
    else if (e.key === '-') step(-1);
    else if (e.key === '0') setZoom(null);
    else return;
    e.preventDefault();
  };
  const onDown = (e: PointerEvent<HTMLImageElement>) => {
    const el = box.current;
    if (e.button !== 0 || e.pointerType !== 'mouse' || !el) return;
    drag.current = {
      x: e.clientX,
      y: e.clientY,
      left: el.scrollLeft,
      top: el.scrollTop,
      moved: false,
    };
    if (large) e.currentTarget.setPointerCapture(e.pointerId);
  };
  const onMove = (e: PointerEvent) => {
    const d = drag.current;
    if (!d || !box.current || !(e.buttons & 1)) return;
    if (Math.hypot(e.clientX - d.x, e.clientY - d.y) > 4) d.moved = true;
    if (!d.moved || !large) return;
    box.current.scrollLeft = d.left - (e.clientX - d.x);
    box.current.scrollTop = d.top - (e.clientY - d.y);
  };

  return (
    <Dialog.Content
      className="img-full"
      data-testid="image-view"
      aria-describedby={undefined}
      onKeyDown={onKey}
      onOpenAutoFocus={(e) => {
        // The picture itself, so the arrow keys scroll it.
        e.preventDefault();
        box.current?.focus();
      }}
    >
      <Dialog.Title className="sr-only">{label}</Dialog.Title>
      <div
        ref={box}
        className={large ? 'img-scroll large' : 'img-scroll'}
        tabIndex={0}
        role="group"
        aria-label={label}
        onClick={(e) => e.target === e.currentTarget && onClose()}
      >
        <img
          ref={img}
          src={url}
          alt={label}
          draggable={false}
          style={
            natural && room
              ? { width: natural.w * scale, height: natural.h * scale }
              : { visibility: 'hidden' }
          }
          onLoad={(e) =>
            setNatural({ w: e.currentTarget.naturalWidth, h: e.currentTarget.naturalHeight })
          }
          onPointerDown={onDown}
          onPointerMove={onMove}
          onClick={(e) => {
            const dragged = drag.current?.moved;
            drag.current = null;
            if (dragged) return;
            if (large) setZoom(null);
            else zoomTo(Math.max(1, fit * 2), { x: e.clientX, y: e.clientY });
          }}
        />
      </div>
      <div className="img-bar">
        <Button
          size="sm"
          variant="ghost"
          aria-label={t('Smaller', 'ย่อ')}
          disabled={!large}
          onClick={() => step(-1)}
        >
          −
        </Button>
        <Button
          size="sm"
          variant="ghost"
          className="num"
          title={t('Show the whole picture', 'แสดงทั้งภาพ')}
          onClick={() => setZoom(null)}
        >
          {Math.round(scale * 100)}%
        </Button>
        <Button
          size="sm"
          variant="ghost"
          aria-label={t('Larger', 'ขยาย')}
          disabled={zoomStep(scale, fit, 1) <= scale}
          onClick={() => step(1)}
        >
          +
        </Button>
        <Dialog.Close asChild>
          <Button size="sm" variant="ghost" aria-label={t('Close', 'ปิด')}>
            ✕
          </Button>
        </Dialog.Close>
      </div>
    </Dialog.Content>
  );
}

export function ImageView({
  open,
  onOpenChange,
  url,
  label,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  url: string;
  label: string;
}) {
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="overlay img-overlay" />
        <View url={url} label={label} onClose={() => onOpenChange(false)} />
      </Dialog.Portal>
    </Dialog.Root>
  );
}
