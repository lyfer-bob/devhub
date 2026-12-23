import { useQuery } from '@tanstack/react-query';
import type { TelegramState } from '@devhub/shared';
import { api } from '../../lib/api';
import { queryClient } from '../../lib/query';

export const TELEGRAM_KEY = ['telegram', 'state'] as const;

export function useTelegram(enabled = true) {
  return useQuery({
    queryKey: TELEGRAM_KEY,
    queryFn: api.telegram.state,
    staleTime: 10_000,
    enabled,
  });
}

export const setTelegramState = (s: TelegramState) => queryClient.setQueryData(TELEGRAM_KEY, s);

/** "482917" → "482 917" */
export const spacedCode = (c: string) => `${c.slice(0, 3)} ${c.slice(3)}`;
