// A session file can be hundreds of MB, nearly all of it pictures Claude looked at. The SDK reads
// the whole file into memory, and the process keeps that memory. So big files are read here line
// by line, without what the chat does not show, and handed to the SDK, which still decides which
// messages belong to the conversation.
import { createReadStream } from 'node:fs';
import type { SessionStore, SessionStoreEntry } from '@anthropic-ai/claude-agent-sdk';

const NEWLINE = 10;

/**
 * The lines of a stream, split at `\n` only. Node's `readline` also splits at U+2028 and U+2029,
 * which may stand unescaped inside a JSON string.
 */
export async function* lines(source: AsyncIterable<Buffer>): AsyncGenerator<string> {
  let rest: Buffer[] = [];
  for await (const chunk of source) {
    let from = 0;
    for (let to; (to = chunk.indexOf(NEWLINE, from)) !== -1; from = to + 1) {
      rest.push(chunk.subarray(from, to));
      const line = Buffer.concat(rest).toString('utf8');
      rest = [];
      if (line.trim()) yield line;
    }
    if (from < chunk.length) rest.push(chunk.subarray(from));
  }
  const last = Buffer.concat(rest).toString('utf8');
  if (last.trim()) yield last;
}

type Block = { source?: { data?: unknown }; content?: unknown };
const blocks = (v: unknown): Block[] => (Array.isArray(v) ? (v as Block[]) : []);

/** Drops the bytes of pictures and documents, and the second copy of every tool result. */
export function slim(entry: SessionStoreEntry): SessionStoreEntry {
  delete entry.toolUseResult;
  const top = blocks((entry.message as { content?: unknown } | undefined)?.content);
  for (const b of top.flatMap((b) => (b ? [b, ...blocks(b.content)] : [])))
    if (typeof b?.source?.data === 'string') b.source.data = '';
  return entry;
}

/** One session file as a read-only store for `getSessionMessages`. */
export function fileStore(file: string): SessionStore {
  return {
    append: () => Promise.reject(new Error('read only')),
    async load() {
      const out: SessionStoreEntry[] = [];
      for await (const line of lines(createReadStream(file, { highWaterMark: 1 << 20 }))) {
        try {
          out.push(slim(JSON.parse(line) as SessionStoreEntry));
        } catch {
          /* a line that is still being written */
        }
      }
      return out;
    },
  };
}
