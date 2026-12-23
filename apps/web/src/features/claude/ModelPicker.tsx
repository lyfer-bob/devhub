import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import { CLAUDE_EFFORTS, t, type ClaudeEffort, type ClaudeModel } from '@devhub/shared';
import type { ModelView } from './util';

const EFFORT_LABEL: Record<ClaudeEffort, () => string> = {
  low: () => t('Low', 'ต่ำ'),
  medium: () => t('Medium', 'กลาง'),
  high: () => t('High', 'สูง'),
  xhigh: () => t('Extra high', 'สูงมาก'),
  max: () => t('Max', 'สูงสุด'),
};

/** The model in use, and a menu to change it, like Claude Code's. */
export function ModelPicker({
  models,
  view,
  loading,
  error,
  onPick,
}: {
  models: ClaudeModel[];
  view: ModelView;
  loading: boolean;
  error: string | null;
  onPick: (p: { model?: ClaudeModel; effort?: ClaudeEffort }) => void;
}) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  // Aliases always point to the latest models; exact ids are the older ones.
  const isMore = (m: ClaudeModel) => m.value.startsWith('claude-');
  const [more, setMore] = useState(false);

  useEffect(() => {
    if (!open) return;
    const outside = (e: PointerEvent) => {
      if (!root.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener('pointerdown', outside);
    root.current?.querySelector<HTMLElement>('[role=menu] [aria-checked=true]')?.focus();
    return () => document.removeEventListener('pointerdown', outside);
  }, [open]);

  const close = () => {
    setOpen(false);
    trigger.current?.focus();
  };
  const onKeyDown = (e: KeyboardEvent) => {
    if (!open) return;
    if (e.key === 'Escape') {
      e.stopPropagation();
      close();
    }
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    e.preventDefault();
    const rows = [...(root.current?.querySelectorAll<HTMLElement>('[role=menu] button') ?? [])];
    const i = rows.indexOf(document.activeElement as HTMLElement);
    const next = e.key === 'ArrowDown' ? i + 1 : i < 0 ? -1 : i - 1;
    rows.at(next % rows.length)?.focus();
  };
  const rowOf = (m: ClaudeModel) => (
    <button
      key={m.value}
      type="button"
      role="menuitemradio"
      aria-checked={view.row?.value === m.value}
      className="model-row"
      onClick={() => {
        onPick({ model: m });
        close();
      }}
    >
      <span className="model-name">
        {m.name}
        {!m.auto && <span className="model-note">{t('no Auto mode', 'ไม่มีโหมด Auto')}</span>}
      </span>
      {m.description && <span className="model-desc">{m.description}</span>}
      <span className="model-check" aria-hidden>
        {view.row?.value === m.value ? '✓' : ''}
      </span>
    </button>
  );
  const older = models.filter(isMore);
  const showMore = more || (!!view.row && isMore(view.row));
  const efforts = CLAUDE_EFFORTS.filter((e) => view.row?.efforts.includes(e));

  return (
    <div className="model-picker" ref={root} onKeyDown={onKeyDown}>
      <button
        ref={trigger}
        type="button"
        className="model-btn"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-label={t(`Model: ${view.name}`, `โมเดล: ${view.name}`)}
        onClick={() => setOpen(!open)}
      >
        <span className="model-btn-name">{view.name}</span>
        {view.effort && <span className="muted">{EFFORT_LABEL[view.effort]()}</span>}
        <span className="muted" aria-hidden>
          ▾
        </span>
      </button>
      {open && (
        <div className="model-menu" role="menu" aria-label={t('Model', 'โมเดล')}>
          {!models.length && (
            <p className="model-empty muted">
              {error ??
                (loading
                  ? t('Asking Claude Code for its models…', 'กำลังถามรายชื่อโมเดลจาก Claude Code…')
                  : t('No models found', 'ไม่พบโมเดล'))}
            </p>
          )}
          {models.filter((m) => !isMore(m)).map(rowOf)}
          {older.length > 0 &&
            (showMore ? (
              <>
                <div className="model-sep">{t('More models', 'โมเดลอื่น')}</div>
                {older.map(rowOf)}
              </>
            ) : (
              <button
                type="button"
                role="menuitem"
                className="model-row"
                onClick={() => setMore(true)}
              >
                <span className="model-name">{t('More models', 'โมเดลอื่น')}</span>
                <span className="model-check" aria-hidden>
                  ›
                </span>
              </button>
            ))}
          {efforts.length > 0 && (
            <div className="model-effort" role="group" aria-label="Effort">
              <span className="muted">Effort</span>
              {efforts.map((e) => (
                <button
                  key={e}
                  type="button"
                  role="menuitemradio"
                  aria-checked={view.effort === e}
                  onClick={() => onPick({ effort: e })}
                >
                  {EFFORT_LABEL[e]()}
                </button>
              ))}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
