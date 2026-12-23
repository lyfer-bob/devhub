import { useMemo, useState } from 'react';
import { Command } from 'cmdk';
import { t, type TimesheetTask } from '@devhub/shared';
import { findTasks } from './findTasks';

const label = (x: Pick<TimesheetTask, 'taskId' | 'title'>) => `${x.taskId} · ${x.title}`;

/** Picks one task by typing part of its ID, title or project. */
export function TaskPicker({
  value,
  tasks,
  onPick,
}: {
  value: Pick<TimesheetTask, 'taskId' | 'title'> | null;
  /** Newest edit first; undefined while loading. */
  tasks: TimesheetTask[] | undefined;
  onPick: (task: TimesheetTask) => void;
}) {
  const [open, setOpen] = useState(value === null);
  const [q, setQ] = useState('');
  const found = useMemo(() => (open ? findTasks(tasks ?? [], q) : []), [open, tasks, q]);

  if (!open && value)
    return (
      <button
        type="button"
        className="input ts-task"
        aria-label={t(`Task: ${label(value)}. Change`, `งาน: ${label(value)} เปลี่ยน`)}
        title={label(value)}
        onClick={() => setOpen(true)}
      >
        {label(value)}
      </button>
    );
  return (
    <Command className="ts-pick" shouldFilter={false} label={t('Task', 'งาน')}>
      <Command.Input
        className="input"
        autoFocus
        placeholder={t('Type a task ID or name…', 'พิมพ์รหัสหรือชื่องาน…')}
        value={q}
        onValueChange={setQ}
        onKeyDown={(e) => {
          if (e.key === 'Escape' && value) {
            e.stopPropagation();
            setOpen(false);
          }
        }}
      />
      <Command.List className="ts-pick-list">
        {tasks === undefined ? (
          <div className="muted ts-pick-note">{t('Loading tasks…', 'กำลังโหลดงาน…')}</div>
        ) : found.length === 0 ? (
          <div className="muted ts-pick-note">{t('No task found', 'ไม่พบงาน')}</div>
        ) : null}
        {found.map((x) => (
          <Command.Item
            key={x.pageId}
            value={x.pageId}
            onSelect={() => {
              onPick(x);
              setQ('');
              setOpen(false);
            }}
          >
            {label(x)}
            <span className="muted"> {x.projectName}</span>
          </Command.Item>
        ))}
      </Command.List>
    </Command>
  );
}
