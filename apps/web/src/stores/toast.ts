import { create } from 'zustand';

export interface ToastItem {
  id: number;
  message: string;
  tone: 'ok' | 'warn' | 'bad';
}

let seq = 0;

export const useToasts = create<{ items: ToastItem[]; dismiss: (id: number) => void }>((set) => ({
  items: [],
  dismiss: (id) => set((s) => ({ items: s.items.filter((t) => t.id !== id) })),
}));

export function toast(message: string, tone: ToastItem['tone'] = 'ok', ms = 2200) {
  const id = ++seq;
  useToasts.setState((s) => ({ items: [...s.items.slice(-2), { id, message, tone }] }));
  setTimeout(() => useToasts.getState().dismiss(id), ms);
  return id;
}
