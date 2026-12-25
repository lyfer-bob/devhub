import type { TgMessage, TgUpdate, TgUser } from './types';

type TgFetch = (url: string, init: RequestInit) => Promise<Response>;

/**
 * In-memory Telegram Bot API for tests and E2E (DEVHUB_FAKES=1). Accepts only its own
 * token; nothing reaches api.telegram.org.
 */
export const FAKE_TG_TOKEN = '123456789:AAFakeTokenForDevHubTestsOnly0000000';
export const FAKE_ME: TgUser = {
  id: 1,
  is_bot: true,
  first_name: 'DevHub',
  username: 'devhub_fake_bot',
};
export const FAKE_OWNER: TgUser = { id: 555004821, is_bot: false, first_name: 'Alex' };
export const FAKE_STRANGER: TgUser = { id: 777000111, is_bot: false, first_name: 'Mallory' };

export interface SentMessage {
  method: string;
  chatId: number;
  messageId: number;
  text: string;
  keyboard: { text: string; callback_data: string }[][] | null;
  entities?: { type: string; offset: number; length: number }[];
  document?: { name: string; size: number };
}

export function createFakeTelegram(opts: { token?: string; pollWaitMs?: number } = {}) {
  const token = opts.token ?? FAKE_TG_TOKEN;
  const pollWait = opts.pollWaitMs ?? 300;
  let nextUpdate = 1;
  let busyOnce = false;
  let broken = { method: '', part: '', times: 0 };
  let nextMsg = 100;
  const queue: TgUpdate[] = [];
  const sent: SentMessage[] = [];
  let wake: (() => void) | null = null;
  let polls = 0;
  let commands: { command: string; description: string }[] = [];

  const ok = (result: unknown) =>
    new Response(JSON.stringify({ ok: true, result }), {
      headers: { 'content-type': 'application/json' },
    });
  const fail = (code: number, description: string) =>
    new Response(JSON.stringify({ ok: false, error_code: code, description }), {
      status: code,
      headers: { 'content-type': 'application/json' },
    });

  const push = (u: Omit<TgUpdate, 'update_id'>) => {
    queue.push({ update_id: nextUpdate++, ...u });
    wake?.();
  };
  const msg = (from: TgUser, extra: Partial<TgMessage>): TgMessage => ({
    message_id: nextMsg++,
    from,
    chat: { id: from.id, type: 'private' },
    date: Math.floor(Date.now() / 1000),
    ...extra,
  });

  const fetch: TgFetch = async (url, init) => {
    const u = new URL(url);
    const m = /^\/bot([^/]+)\/(\w+)$/.exec(u.pathname);
    if (!m) return fail(404, 'Not Found');
    if (m[1] !== token) return fail(401, 'Unauthorized');
    const method = m[2]!;
    const ct = new Headers(init.headers).get('content-type') ?? '';
    const body =
      init.body instanceof FormData
        ? Object.fromEntries(init.body.entries())
        : ct.startsWith('multipart/form-data')
          ? // Over HTTP (fake-services): parse the raw multipart body.
            Object.fromEntries(
              (
                await new Response(init.body as ConstructorParameters<typeof Response>[0], {
                  headers: { 'content-type': ct },
                }).formData()
              ).entries(),
            )
          : (JSON.parse(String(init.body ?? '{}')) as Record<string, unknown>);
    if (broken.times && broken.method === method && String(body.text ?? '').includes(broken.part)) {
      broken.times -= 1;
      return fail(500, 'Internal Server Error');
    }
    switch (method) {
      case 'getMe':
        return ok(FAKE_ME);
      case 'deleteWebhook':
        return ok(true);
      case 'setMyCommands':
        commands = body.commands as typeof commands;
        return ok(true);
      case 'getUpdates': {
        polls += 1;
        const offset = Number(body.offset ?? 0);
        // Confirmed updates are dropped, like Telegram does.
        while (queue.length && queue[0]!.update_id < offset) queue.shift();
        if (!queue.length) {
          await new Promise<void>((resolve, reject) => {
            const t = setTimeout(done, pollWait);
            function done() {
              clearTimeout(t);
              wake = null;
              resolve();
            }
            wake = done;
            init.signal?.addEventListener('abort', () => {
              clearTimeout(t);
              wake = null;
              reject(Object.assign(new Error('aborted'), { name: 'AbortError' }));
            });
          });
        }
        return ok(queue.filter((x) => x.update_id >= offset));
      }
      case 'sendMessage': {
        if (busyOnce) {
          busyOnce = false;
          return new Response(
            JSON.stringify({
              ok: false,
              error_code: 429,
              description: 'Too Many Requests: retry after 1',
              parameters: { retry_after: 1 },
            }),
            { status: 429 },
          );
        }
        const id = nextMsg++;
        const reply = body.reply_markup as
          { inline_keyboard?: SentMessage['keyboard'] } | undefined;
        sent.push({
          method,
          chatId: Number(body.chat_id),
          messageId: id,
          text: String(body.text),
          keyboard: reply?.inline_keyboard ?? null,
          entities: body.entities as SentMessage['entities'],
        });
        return ok({
          message_id: id,
          chat: { id: Number(body.chat_id), type: 'private' },
          date: 0,
          text: body.text,
        });
      }
      case 'editMessageText': {
        const reply = body.reply_markup as
          { inline_keyboard?: SentMessage['keyboard'] } | undefined;
        sent.push({
          method,
          chatId: Number(body.chat_id),
          messageId: Number(body.message_id),
          text: String(body.text),
          keyboard: reply?.inline_keyboard ?? null,
          entities: body.entities as SentMessage['entities'],
        });
        return ok(true);
      }
      case 'answerCallbackQuery':
        return ok(true);
      case 'sendDocument': {
        const doc = body.document as File;
        const id = nextMsg++;
        sent.push({
          method,
          chatId: Number(body.chat_id),
          messageId: id,
          text: String(body.caption ?? ''),
          keyboard: null,
          document: { name: doc.name, size: doc.size },
        });
        return ok({ message_id: id, chat: { id: Number(body.chat_id), type: 'private' }, date: 0 });
      }
      default:
        return fail(404, `fake: ${method} not implemented`);
    }
  };

  return {
    fetch,
    token,
    sent,
    get polls() {
      return polls;
    },
    /** The commands of the chat's menu button. */
    get commands() {
      return commands;
    },
    /** A text message from a user. */
    say(text: string, from: TgUser = FAKE_OWNER, secondsAgo = 0) {
      const date = Math.floor(Date.now() / 1000) - secondsAgo;
      push({ message: msg(from, { text, date }) });
    },
    /** A text message in a group chat (the bot must refuse it). */
    group(text: string, from: TgUser = FAKE_OWNER) {
      push({ message: { ...msg(from, { text }), chat: { id: -100123, type: 'group' } } });
    },
    /** A picture with a caption. */
    photo(caption: string, from: TgUser = FAKE_OWNER) {
      push({ message: msg(from, { caption, photo: [{ file_id: 'p1', width: 1, height: 1 }] }) });
    },
    /** The next `times` calls of this method whose text contains `part` fail. */
    breaks(method: string, times: number, part = '') {
      broken = { method, part, times };
    },
    /** The next message is refused once with "too many requests". */
    busy() {
      busyOnce = true;
    },
    /** Taps an inline button. */
    tap(data: string, messageId: number, from: TgUser = FAKE_OWNER) {
      push({
        callback_query: {
          id: `cb-${nextUpdate}`,
          from,
          data,
          message: { message_id: messageId, chat: { id: from.id, type: 'private' }, date: 0 },
        },
      });
    },
    /** Messages sent to a chat (newest last). */
    to(chatId: number = FAKE_OWNER.id) {
      return sent.filter((s) => s.chatId === chatId);
    },
  };
}
export type FakeTelegram = ReturnType<typeof createFakeTelegram>;
