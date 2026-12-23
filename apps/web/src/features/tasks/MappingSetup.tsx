import { useEffect, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { t, type PropertyMeta, type TaskMapping } from '@devhub/shared';
import { Button, Spinner } from '@devhub/ui';
import { api } from '../../lib/api';
import { queryClient } from '../../lib/query';
import { toast } from '../../stores/toast';
import { errMsg } from '../claude/util';
import { guessMapping } from './model';
import { tk } from './queries';

type Role = Exclude<keyof TaskMapping['tasks'], 'dataSourceId'>;
const roleList = (): { key: Role; label: string; types: string[]; required?: boolean }[] => [
  { key: 'title', label: t('Title', 'ชื่องาน'), types: ['title'], required: true },
  {
    key: 'status',
    label: t('Status (board columns)', 'สถานะ (คอลัมน์ของ Board)'),
    types: ['status', 'select'],
  },
  {
    key: 'taskId',
    label: t('Task ID (used to name the branch)', 'รหัสงาน (ใช้ตั้งชื่อ branch)'),
    types: ['unique_id', 'rich_text', 'formula'],
  },
  { key: 'assignee', label: t('Assignee', 'ผู้รับผิดชอบ'), types: ['people'] },
  { key: 'due', label: t('Due date (calendar)', 'กำหนดส่ง (Calendar)'), types: ['date'] },
  { key: 'project', label: t('Project', 'โปรเจกต์'), types: ['relation', 'select', 'rich_text'] },
  {
    key: 'difficulty',
    label: t('Difficulty 1–5 (used for points)', 'ความยาก 1–5 (ใช้คิด Point)'),
    types: ['number', 'select', 'status'],
  },
];

function SourceSelect({
  label,
  value,
  onChange,
  sources,
  optional,
}: {
  label: string;
  value: string | null;
  onChange: (v: string | null) => void;
  sources: { id: string; title: string }[];
  optional?: boolean;
}) {
  return (
    <label className="map-row">
      <span>{label}</span>
      <select
        className="input"
        aria-label={label}
        value={value ?? ''}
        onChange={(e) => onChange(e.target.value || null)}
      >
        <option value="">
          {optional ? t('— Not used —', '— ไม่ใช้ —') : t('— Choose —', '— เลือก —')}
        </option>
        {sources.map((s) => (
          <option key={s.id} value={s.id}>
            {s.title}
          </option>
        ))}
      </select>
    </label>
  );
}

/** Which Notion data source is which, and which property means what. Stored locally. */
export function MappingSetup({
  current,
  onDone,
}: {
  current: TaskMapping | null;
  onDone?: () => void;
}) {
  const sources = useQuery({ queryKey: ['tasks', 'sources'], queryFn: api.tasks.sources });
  const [tasksDs, setTasksDs] = useState<string | null>(current?.tasks.dataSourceId ?? null);
  const [projects, setProjects] = useState<string | null>(current?.projects ?? null);
  const [leave, setLeave] = useState<string | null>(current?.leave ?? null);
  const [ot, setOt] = useState<string | null>(current?.ot ?? null);
  const [roles, setRoles] = useState<TaskMapping['tasks'] | null>(current?.tasks ?? null);
  const [busy, setBusy] = useState(false);
  const schema = useQuery({
    queryKey: ['tasks', 'schema', tasksDs],
    queryFn: () => api.tasks.schema(tasksDs!),
    enabled: !!tasksDs,
  });

  // Guess the roles when the Tasks source changes (keep the saved mapping for the same source).
  useEffect(() => {
    if (!schema.data || !tasksDs) return;
    setRoles((r) =>
      r && r.dataSourceId === tasksDs ? r : guessMapping(tasksDs, schema.data, projects),
    );
  }, [schema.data, tasksDs, projects]);

  const list = sources.data ?? [];
  const props: PropertyMeta[] = schema.data ?? [];
  const save = async () => {
    if (!roles) return;
    setBusy(true);
    try {
      await api.tasks.setMapping({ tasks: roles, projects, leave, ot });
      toast(
        t('Settings saved. Fetching tasks from Notion…', 'บันทึกการตั้งค่าแล้ว กำลังดึงงานจาก Notion…'),
      );
      await queryClient.invalidateQueries({ queryKey: tk.board });
      onDone?.();
    } catch (e) {
      toast(errMsg(e), 'bad', 5000);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="card map-setup" data-testid="mapping-setup">
      <div className="card-h">
        {t('Choose Notion databases', 'เลือก database ใน Notion')}
        <span className="sub">
          {t(
            'The integration needs access to the database first (⋯ → Connections)',
            'integration ต้องได้รับสิทธิ์ใน database นั้นก่อน (⋯ → Connections)',
          )}
        </span>
      </div>
      <div className="card-b">
        {sources.isLoading && <Spinner />}
        {sources.error && <p className="status-bad">{errMsg(sources.error)}</p>}
        {sources.data && !list.length && (
          <p className="status-bad">
            {t(
              'No database the integration can access — open the database in Notion, then ⋯ → Connections → add the integration',
              'ไม่พบ database ที่ integration เข้าถึงได้ — เปิด database ใน Notion แล้วกด ⋯ → Connections → เพิ่ม integration',
            )}
          </p>
        )}
        {list.length > 0 && (
          <>
            <SourceSelect
              label={t('Tasks', 'งาน (Tasks)')}
              value={tasksDs}
              onChange={setTasksDs}
              sources={list}
            />
            <SourceSelect
              label={t('Projects', 'โปรเจกต์ (Projects)')}
              value={projects}
              onChange={setProjects}
              sources={list}
              optional
            />
            <SourceSelect
              label={t('Leave', 'วันลา (Leave)')}
              value={leave}
              onChange={setLeave}
              sources={list}
              optional
            />
            <SourceSelect label="OT" value={ot} onChange={setOt} sources={list} optional />
          </>
        )}
        {tasksDs && schema.isLoading && <Spinner />}
        {schema.error && <p className="status-bad">{errMsg(schema.error)}</p>}
        {roles && props.length > 0 && (
          <>
            <div className="map-sep">
              {t('Which property means what', 'property ไหนหมายถึงอะไร')}
            </div>
            {roleList().map((r) => {
              const options = props.filter((p) => r.types.includes(p.type));
              return (
                <label className="map-row" key={r.key}>
                  <span>{r.label}</span>
                  <select
                    className="input"
                    aria-label={r.label}
                    value={roles[r.key] ?? ''}
                    onChange={(e) =>
                      setRoles({ ...roles, [r.key]: e.target.value || (r.required ? '' : null) })
                    }
                  >
                    {!r.required && <option value="">{t('— Not used —', '— ไม่ใช้ —')}</option>}
                    {options.map((p) => (
                      <option key={p.id} value={p.id}>
                        {p.name} ({p.type})
                      </option>
                    ))}
                  </select>
                </label>
              );
            })}
          </>
        )}
        <div className="row" style={{ justifyContent: 'flex-end', marginTop: 12, gap: 8 }}>
          {onDone && current && (
            <Button variant="ghost" onClick={onDone}>
              {t('Cancel', 'ยกเลิก')}
            </Button>
          )}
          <Button variant="primary" disabled={!roles?.title || busy} onClick={() => void save()}>
            {t('Save and fetch tasks', 'บันทึกและดึงงาน')}
          </Button>
        </div>
      </div>
    </div>
  );
}
