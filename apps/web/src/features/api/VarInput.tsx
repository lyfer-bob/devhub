import { useRef, type InputHTMLAttributes } from 'react';
import { t } from '@devhub/shared';

/** Text input that colours `{{vars}}`: known = accent, unknown = red (as in demo.html). */
export function VarInput({
  value,
  onChange,
  known,
  className,
  ...rest
}: Omit<InputHTMLAttributes<HTMLInputElement>, 'onChange' | 'value'> & {
  value: string;
  onChange: (v: string) => void;
  known: Set<string>;
}) {
  const overlay = useRef<HTMLDivElement>(null);
  const sync = (el: HTMLInputElement) => {
    if (overlay.current) overlay.current.scrollLeft = el.scrollLeft;
  };
  const parts = value.split(/(\{\{[^{}]*\}\})/g);
  return (
    <div className={`var-input ${className ?? ''}`}>
      <div className="var-overlay" ref={overlay} aria-hidden>
        {parts.map((p, i) => {
          const m = /^\{\{\s*([^{}\s]*)\s*\}\}$/.exec(p);
          if (!m) return <span key={i}>{p}</span>;
          const ok = known.has(m[1]!) || m[1]!.startsWith('$');
          return (
            <span
              key={i}
              className={ok ? 'var' : 'var missing'}
              title={ok ? undefined : t(`Unknown variable ${m[1]}`, `ไม่พบตัวแปร ${m[1]}`)}
            >
              {p}
            </span>
          );
        })}
        {'​'}
      </div>
      <input
        {...rest}
        value={value}
        spellCheck={false}
        autoComplete="off"
        onChange={(e) => {
          onChange(e.target.value);
          sync(e.target);
        }}
        onScroll={(e) => sync(e.currentTarget)}
        onKeyUp={(e) => sync(e.currentTarget)}
        onSelect={(e) => sync(e.currentTarget)}
      />
    </div>
  );
}
