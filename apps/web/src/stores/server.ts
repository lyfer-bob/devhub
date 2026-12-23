import { create } from 'zustand';

export type ServerStatus = 'no-session' | 'connecting' | 'online' | 'offline';

export const useServerStatus = create<{ status: ServerStatus; set: (s: ServerStatus) => void }>(
  (set) => ({
    status: 'connecting',
    set: (status) => set({ status }),
  }),
);
