import { useEffect } from 'react';
import { useNavigate } from '@tanstack/react-router';
import { PAGES } from '@devhub/shared';
import { useUi } from '../stores/ui';

const isTyping = (el: EventTarget | null) =>
  el instanceof HTMLElement &&
  (el.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(el.tagName));

/** Cmd/Ctrl+K opens the palette; G then a letter jumps to a page (G→A API, G→G Git …); ? lists them. */
export function useHotkeys() {
  const navigate = useNavigate();
  useEffect(() => {
    let gAt = 0;
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        const ui = useUi.getState();
        ui.setPalette(!ui.paletteOpen);
        return;
      }
      if (e.metaKey || e.ctrlKey || e.altKey || isTyping(e.target)) return;
      const { paletteOpen, wizardOpen, shortcutsOpen } = useUi.getState();
      if (paletteOpen || wizardOpen || shortcutsOpen) return;
      // Ignore keys typed inside any open dialog (drawers, editors).
      if (document.querySelector('[role="dialog"]')) return;
      if (e.key === '?') {
        e.preventDefault();
        useUi.getState().setShortcuts(true);
        return;
      }
      const key = e.key.toLowerCase();
      if (gAt && Date.now() - gAt < 1000) {
        gAt = 0;
        const page = PAGES.find((p) => p.goKey === key);
        if (page) {
          e.preventDefault();
          void navigate({ to: page.path });
        }
        return;
      }
      if (key === 'g') gAt = Date.now();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [navigate]);
}
