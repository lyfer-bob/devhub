import { create } from 'zustand';

export type DashTab = 'ov' | 'pts';

/** The open Dashboard view; the top bar's person filter needs to know it. */
export const useDashTab = create<{ tab: DashTab }>(() => ({ tab: 'ov' }));
