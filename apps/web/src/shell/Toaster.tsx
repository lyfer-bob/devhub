import { useToasts } from '../stores/toast';

export function Toaster() {
  const items = useToasts((s) => s.items);
  return (
    <div className="toasts" role="status" aria-live="polite">
      {items.map((t) => (
        <div key={t.id} className="toast">
          <span className={`dot${t.tone === 'ok' ? '' : t.tone === 'warn' ? ' warn' : ' bad'}`} />
          {t.message}
        </div>
      ))}
    </div>
  );
}
