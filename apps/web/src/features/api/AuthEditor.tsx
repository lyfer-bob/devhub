import { t, type Auth } from '@devhub/shared';
import { VarInput } from './VarInput';

const TYPES = (): { value: Auth['type']; label: string }[] => [
  { value: 'inherit', label: t('Inherit from folder/collection', 'สืบทอดจาก folder/collection') },
  { value: 'none', label: t('None', 'ไม่มี') },
  { value: 'bearer', label: 'Bearer token' },
  { value: 'basic', label: 'Basic auth' },
  { value: 'apikey', label: 'API key' },
];

const blank = (type: Auth['type']): Auth =>
  type === 'bearer'
    ? { type, token: '' }
    : type === 'basic'
      ? { type, username: '', password: '' }
      : type === 'apikey'
        ? { type, key: 'X-API-Key', value: '', in: 'header' }
        : { type };

export function AuthEditor({
  auth,
  onChange,
  known,
  allowInherit = true,
  inheritedFrom,
}: {
  auth: Auth;
  onChange: (a: Auth) => void;
  known: Set<string>;
  allowInherit?: boolean;
  inheritedFrom?: string;
}) {
  return (
    <div className="form-grid">
      <label>{t('Type', 'ชนิด')}</label>
      <select
        className="input"
        aria-label={t('Auth type', 'ชนิด auth')}
        value={auth.type}
        onChange={(e) => onChange(blank(e.target.value as Auth['type']))}
      >
        {TYPES()
          .filter((o) => allowInherit || o.value !== 'inherit')
          .map((o) => (
            <option key={o.value} value={o.value}>
              {o.label}
            </option>
          ))}
      </select>
      {auth.type === 'inherit' && (
        <p className="hint span2">
          {inheritedFrom ??
            t(
              'Uses the auth of the folder or collection above',
              'ใช้ auth ของ folder หรือ collection ที่อยู่ด้านบน',
            )}
        </p>
      )}
      {auth.type === 'bearer' && (
        <>
          <label>Token</label>
          <VarInput
            value={auth.token}
            onChange={(token) => onChange({ ...auth, token })}
            known={known}
            placeholder="{{token}}"
            aria-label="Bearer token"
          />
        </>
      )}
      {auth.type === 'basic' && (
        <>
          <label>Username</label>
          <VarInput
            value={auth.username}
            onChange={(username) => onChange({ ...auth, username })}
            known={known}
            aria-label="Username"
          />
          <label>Password</label>
          <VarInput
            value={auth.password}
            onChange={(password) => onChange({ ...auth, password })}
            known={known}
            placeholder="{{password}}"
            aria-label="Password"
          />
        </>
      )}
      {auth.type === 'apikey' && (
        <>
          <label>Key</label>
          <VarInput
            value={auth.key}
            onChange={(key) => onChange({ ...auth, key })}
            known={known}
            aria-label="API key name"
          />
          <label>Value</label>
          <VarInput
            value={auth.value}
            onChange={(value) => onChange({ ...auth, value })}
            known={known}
            placeholder="{{apiKey}}"
            aria-label="API key value"
          />
          <label>{t('Send in', 'ส่งใน')}</label>
          <select
            className="input"
            aria-label={t('Send API key in', 'ส่ง API key ใน')}
            value={auth.in}
            onChange={(e) => onChange({ ...auth, in: e.target.value as 'header' | 'query' })}
          >
            <option value="header">Header</option>
            <option value="query">Query params</option>
          </select>
        </>
      )}
      {(auth.type === 'bearer' || auth.type === 'basic' || auth.type === 'apikey') && (
        <p className="hint span2">
          {t(
            'Use a secret variable such as {{token}} (kept in the Keychain) rather than typing the real value into the file',
            'แนะนำให้ใช้ตัวแปรลับ เช่น {{token}} (ค่าเก็บใน Keychain) แทนการพิมพ์ค่าจริงลงไฟล์',
          )}
        </p>
      )}
    </div>
  );
}
