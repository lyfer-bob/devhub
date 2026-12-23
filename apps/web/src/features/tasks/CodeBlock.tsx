import { useEffect, useState } from 'react';
import { t } from '@devhub/shared';
import { toast } from '../../stores/toast';

const MAX_COLOURED = 60_000;

/** A fenced code block of an answer: coloured by language, with a copy button. */
export function CodeBlock({ lang, text }: { lang: string; text: string }) {
  const [done, setDone] = useState<{ text: string; parts: [string, string][] } | null>(null);
  useEffect(() => {
    if (!lang || text.length > MAX_COLOURED) return;
    let alive = true;
    // Waits for a pause while the answer is still coming in.
    const timer = setTimeout(() => {
      import('../git/diff/highlight')
        .then((m) => m.highlight(text, lang))
        .then((parts) => alive && parts && setDone({ text, parts }))
        .catch(() => {}); // Plain text is fine.
    }, 60);
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }, [lang, text]);
  // Colours stay on the part already done while more text arrives.
  const usable = done && text.startsWith(done.text) ? done : null;
  return (
    <div className="md-block" data-testid="code-block">
      <div className="md-block-h">
        <span>{lang}</span>
        <button
          type="button"
          onClick={() =>
            void navigator.clipboard.writeText(text).then(
              () => toast(t('Copied', 'คัดลอกแล้ว'), 'ok'),
              () => toast(t('Could not copy', 'คัดลอกไม่ได้'), 'bad'),
            )
          }
        >
          {t('Copy', 'คัดลอก')}
        </button>
      </div>
      <pre className="md-code">
        <code>
          {usable?.parts.map(([s, cls], i) =>
            cls ? (
              <span key={i} className={cls}>
                {s}
              </span>
            ) : (
              s
            ),
          )}
          {usable ? text.slice(usable.text.length) : text}
        </code>
      </pre>
    </div>
  );
}
