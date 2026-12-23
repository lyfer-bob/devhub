import {
  useState,
  type ButtonHTMLAttributes,
  type HTMLAttributes,
  type InputHTMLAttributes,
  type ReactNode,
} from 'react';

/**
 * The few words this package shows itself. The app's language lives in @devhub/shared, which
 * this package doesn't depend on; the app mirrors it onto <html lang> before rendering.
 */
const tr = (en: string, th: string) =>
  typeof document !== 'undefined' && document.documentElement.lang === 'th' ? th : en;

const cx = (...parts: (string | false | null | undefined)[]) => parts.filter(Boolean).join(' ');

type ButtonVariant = 'default' | 'primary' | 'ghost' | 'green' | 'red';

export function Button({
  variant = 'default',
  size,
  className,
  type = 'button',
  ...rest
}: ButtonHTMLAttributes<HTMLButtonElement> & { variant?: ButtonVariant; size?: 'sm' }) {
  return (
    <button
      type={type}
      className={cx('btn', variant !== 'default' && variant, size, className)}
      {...rest}
    />
  );
}

export function Card({ className, ...rest }: HTMLAttributes<HTMLDivElement>) {
  return <div className={cx('card', className)} {...rest} />;
}

export type TagTone = 'default' | 'accent' | 'green' | 'yellow' | 'red' | 'blue';
export function Tag({
  tone = 'default',
  className,
  ...rest
}: HTMLAttributes<HTMLSpanElement> & { tone?: TagTone }) {
  return <span className={cx('tag', tone !== 'default' && tone, className)} {...rest} />;
}

export function Kbd({ children }: { children: ReactNode }) {
  return <span className="kbd">{children}</span>;
}

export function Spinner() {
  return <span className="spin2" role="status" aria-label={tr('Loading', 'กำลังโหลด')} />;
}

export function Progress({ value, label }: { value: number; label?: string }) {
  const pct = Math.max(0, Math.min(100, value * 100));
  return (
    <div
      className="progress"
      role="progressbar"
      aria-valuenow={Math.round(pct)}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-label={label}
    >
      <div style={{ width: `${pct}%` }} />
    </div>
  );
}

export function Segmented<T extends string>({
  options,
  value,
  onChange,
  label,
}: {
  options: readonly { value: T; label: ReactNode }[];
  value: T;
  onChange: (v: T) => void;
  label?: string;
}) {
  return (
    <div className="seg" role="radiogroup" aria-label={label}>
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          role="radio"
          aria-checked={o.value === value}
          className={o.value === value ? 'on' : undefined}
          onClick={() => onChange(o.value)}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}

export function Input({ className, ...rest }: InputHTMLAttributes<HTMLInputElement>) {
  return <input className={cx('input', className)} {...rest} />;
}

/** Secret input with show/hide. Never prefilled: the UI never receives stored secrets. */
export function PasswordField(props: Omit<InputHTMLAttributes<HTMLInputElement>, 'type'>) {
  const [shown, setShown] = useState(false);
  return (
    <div className="pw">
      <input
        className="input"
        type={shown ? 'text' : 'password'}
        autoComplete="off"
        spellCheck={false}
        {...props}
      />
      <button type="button" onClick={() => setShown((s) => !s)}>
        {shown ? tr('Hide', 'ซ่อน') : tr('Show', 'แสดง')}
      </button>
    </div>
  );
}

export type PillState = 'on' | 'off' | 'pending';
export function StatusPill({ state }: { state: PillState }) {
  if (state === 'on') return <span className="pill on">● {tr('Connected', 'เชื่อมต่อแล้ว')}</span>;
  if (state === 'pending')
    return (
      <span className="pill pending">
        <span className="spin2" />
        {tr('Connecting', 'กำลังเชื่อมต่อ')}
      </span>
    );
  return <span className="pill off">{tr('Not connected', 'ยังไม่เชื่อมต่อ')}</span>;
}

export function EmptyState({
  icon,
  title,
  children,
}: {
  icon: ReactNode;
  title: ReactNode;
  children?: ReactNode;
}) {
  return (
    <div className="empty">
      <div className="empty-ic">{icon}</div>
      <h2>{title}</h2>
      {children}
    </div>
  );
}
