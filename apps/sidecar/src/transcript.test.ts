import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { getSessionMessages } from '@anthropic-ai/claude-agent-sdk';
import { describe, expect, it } from 'vitest';
import { fileStore, lines } from './transcript';

async function* bytes(text: string, size: number) {
  const all = Buffer.from(text);
  for (let i = 0; i < all.length; i += size) yield all.subarray(i, i + size);
}

describe('session files', () => {
  it('splits at newlines only, whatever the chunks are', async () => {
    // U+2028 is a line end for Node's readline; Thai letters are three bytes each.
    const text = '{"a":"one\u2028two"}\r\n\n{"b":"สวัสดี"}\nlast';
    for (const size of [1, 2, 7, 1000]) {
      const got: string[] = [];
      for await (const l of lines(bytes(text, size))) got.push(l.trim());
      expect(got).toEqual(['{"a":"one\u2028two"}', '{"b":"สวัสดี"}', 'last']);
    }
  });

  it('gives the SDK the same conversation without the pictures', async () => {
    const id = 'aaaaaaaa-1111-4222-8333-444444444444';
    const file = join(mkdtempSync(join(tmpdir(), 'devhub-transcript-')), `${id}.jsonl`);
    const picture = { type: 'image', source: { type: 'base64', data: 'A'.repeat(50_000) } };
    const entry = (n: number, type: string, content: unknown, more = {}) => ({
      type,
      uuid: `00000000-0000-4000-8000-00000000000${n}`,
      parentUuid: n > 1 ? `00000000-0000-4000-8000-00000000000${n - 1}` : null,
      sessionId: id,
      timestamp: `2026-12-01T09:00:0${n}.000Z`,
      message: { role: type, content },
      ...more,
    });
    const result = { type: 'tool_result', tool_use_id: 't1', content: [picture] };
    const rows = [
      entry(1, 'user', 'look\u2028here'),
      entry(2, 'assistant', [{ type: 'tool_use', id: 't1', name: 'Read', input: {} }]),
      entry(3, 'user', [result], { toolUseResult: { file: picture } }),
      entry(4, 'assistant', [{ type: 'text', text: 'done' }]),
    ];
    writeFileSync(file, `${rows.map((r) => JSON.stringify(r)).join('\n')}\n{"type":"assi`);

    const got = await getSessionMessages(id, { dir: tmpdir(), sessionStore: fileStore(file) });
    expect(got.map((m) => m.uuid)).toEqual(rows.map((r) => r.uuid));
    expect(got[0]!.message).toMatchObject({ content: 'look\u2028here' });
    const text = JSON.stringify(got);
    expect(text).toContain('"type":"image"');
    expect(text.length).toBeLessThan(5000);
  });
});
