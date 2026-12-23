import { create } from 'zustand';

/** An in-app "are you sure?" (the desktop webview has no reliable window.confirm or prompt). */
export interface ConfirmRequest {
  title: string;
  body?: string;
  ok?: string;
  danger?: boolean;
  /** Optional checkbox, e.g. "also delete the files"; its value comes back in the result. */
  check?: string;
  /** Asks for a line of text; this is the field's label. OK needs a value. */
  input?: string;
}

export interface ConfirmResult {
  ok: boolean;
  checked: boolean;
  text: string;
}

interface State {
  req: (ConfirmRequest & { resolve: (r: ConfirmResult) => void }) | null;
}

export const useConfirm = create<State>(() => ({ req: null }));

export function ask(req: ConfirmRequest): Promise<ConfirmResult> {
  return new Promise((resolve) => {
    useConfirm.getState().req?.resolve({ ok: false, checked: false, text: '' });
    useConfirm.setState({ req: { ...req, resolve } });
  });
}

/** `true` when the user pressed the confirm button. */
export const confirmAction = async (req: ConfirmRequest) => (await ask(req)).ok;

/** One line of text, or null when cancelled. */
export async function askText(req: ConfirmRequest & { input: string }): Promise<string | null> {
  const r = await ask(req);
  return r.ok ? r.text.trim() : null;
}
