import {
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent,
  type PointerEvent,
  type ReactNode,
} from 'react';
import { t } from '@devhub/shared';
import { DEFAULT_PANES, useGit, type Panes } from './store';

const MIN_SIDE = 160;
const MIN_MID = 260;
const SPLIT = 14;

/** Fit the saved widths into the window: History keeps at least MIN_MID px. */
export function fitPanes(p: Panes, total: number): Panes {
  const room = Math.max(0, total - 2 * SPLIT - MIN_MID);
  let left = Math.max(MIN_SIDE, p.left);
  let right = Math.max(MIN_SIDE, p.right);
  if (left + right > room) {
    // Shrink both sides in proportion, never under MIN_SIDE.
    const k = room / (left + right);
    left = Math.max(MIN_SIDE, Math.floor(left * k));
    right = Math.max(MIN_SIDE, Math.floor(right * k));
  }
  return { left, right };
}

function Splitter({
  side,
  label,
  onDrag,
  onStep,
  onReset,
}: {
  side: 'left' | 'right';
  label: string;
  onDrag: (dx: number) => void;
  onStep: (dx: number) => void;
  onReset: () => void;
}) {
  const start = useRef<number | null>(null);
  const down = (e: PointerEvent<HTMLDivElement>) => {
    start.current = e.clientX;
    e.currentTarget.setPointerCapture(e.pointerId);
    document.body.classList.add('resizing');
  };
  const move = (e: PointerEvent<HTMLDivElement>) => {
    if (start.current === null) return;
    onDrag(e.clientX - start.current);
  };
  const up = (e: PointerEvent<HTMLDivElement>) => {
    if (start.current === null) return;
    start.current = null;
    e.currentTarget.releasePointerCapture(e.pointerId);
    document.body.classList.remove('resizing');
    onDrag(Number.NaN); // commit
  };
  const key = (e: KeyboardEvent<HTMLDivElement>) => {
    const step = e.shiftKey ? 64 : 16;
    if (e.key === 'ArrowLeft') onStep(-step);
    else if (e.key === 'ArrowRight') onStep(step);
    else return;
    e.preventDefault();
  };
  return (
    <div
      className="splitter"
      role="separator"
      aria-orientation="vertical"
      aria-label={label}
      tabIndex={0}
      title={t('Drag to resize · double-click to reset', 'ลากเพื่อปรับความกว้าง · ดับเบิลคลิกเพื่อคืนค่าเดิม')}
      data-side={side}
      onPointerDown={down}
      onPointerMove={move}
      onPointerUp={up}
      onPointerCancel={up}
      onDoubleClick={onReset}
      onKeyDown={key}
    />
  );
}

/**
 * Three columns with draggable splitters. Widths are saved; when the window is too narrow
 * they shrink so History keeps room. "Widen" still gives the diff most of the width.
 */
export function GitPanes({
  left,
  mid,
  right,
}: {
  left: ReactNode;
  mid: ReactNode;
  right: ReactNode;
}) {
  const saved = useGit((s) => s.panes);
  const setPanes = useGit((s) => s.setPanes);
  const wide = useGit((s) => s.wide);
  const box = useRef<HTMLDivElement>(null);
  const [total, setTotal] = useState(0);
  // While dragging: widths not yet saved.
  const [draft, setDraft] = useState<Panes | null>(null);
  const base = useRef<Panes>(saved);

  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setTotal(el.clientWidth));
    ro.observe(el);
    setTotal(el.clientWidth);
    return () => ro.disconnect();
  }, []);

  const shown = fitPanes(draft ?? saved, total || 10_000);
  const drag = (side: 'left' | 'right') => (dx: number) => {
    if (Number.isNaN(dx)) {
      if (draft) setPanes(fitPanes(draft, total));
      setDraft(null);
      base.current = saved;
      return;
    }
    if (!draft) base.current = shown;
    const b = base.current;
    // The right splitter moves left as the right pane grows.
    setDraft(side === 'left' ? { ...b, left: b.left + dx } : { ...b, right: b.right - dx });
  };
  const step = (side: 'left' | 'right') => (dx: number) => {
    const p =
      side === 'left' ? { ...shown, left: shown.left + dx } : { ...shown, right: shown.right - dx };
    setPanes(fitPanes(p, total));
  };
  const reset = () => setPanes(DEFAULT_PANES);

  const cols =
    wide && !draft
      ? `${shown.left}px ${SPLIT}px minmax(${MIN_MID}px, 0.8fr) ${SPLIT}px minmax(0, 1.6fr)`
      : `${shown.left}px ${SPLIT}px minmax(${MIN_MID}px, 1fr) ${SPLIT}px ${shown.right}px`;
  return (
    <div
      ref={box}
      className="split git-layout"
      style={{ gridTemplateColumns: cols }}
      data-left={shown.left}
      data-right={shown.right}
    >
      {left}
      <Splitter
        side="left"
        label={t('Resize the branch column', 'ปรับความกว้างช่อง branch')}
        onDrag={drag('left')}
        onStep={step('left')}
        onReset={reset}
      />
      {mid}
      <Splitter
        side="right"
        label={t('Resize the commit details column', 'ปรับความกว้างช่องรายละเอียด commit')}
        onDrag={drag('right')}
        onStep={step('right')}
        onReset={reset}
      />
      {right}
    </div>
  );
}
