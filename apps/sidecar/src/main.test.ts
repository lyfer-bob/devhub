import { spawn } from 'node:child_process';
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import { lines as linesOf } from './transcript';

// The stdio protocol, end to end, with the scripted fake SDK (no model is called).
const kids: ReturnType<typeof spawn>[] = [];
afterEach(() => {
  for (const k of kids.splice(0)) k.kill();
});

function start() {
  const child = spawn(process.execPath, ['--import', 'tsx', 'src/main.ts'], {
    cwd: join(import.meta.dirname, '..'),
    env: { ...process.env, DEVHUB_CLAUDE_FAKE: '1' },
    stdio: ['pipe', 'pipe', 'ignore'],
  });
  kids.push(child);
  const lines: Record<string, unknown>[] = [];
  const waiters: (() => void)[] = [];
  void (async () => {
    for await (const l of linesOf(child.stdout!)) {
      lines.push(JSON.parse(l) as Record<string, unknown>);
      waiters.splice(0).forEach((w) => w());
    }
  })();
  const next = async (pred: (m: Record<string, unknown>) => boolean) => {
    for (;;) {
      const hit = lines.find(pred);
      if (hit) return hit;
      await new Promise<void>((r) => waiters.push(r));
    }
  };
  let id = 0;
  const call = async (method: string, params: Record<string, unknown>) => {
    const my = ++id;
    child.stdin!.write(`${JSON.stringify({ id: my, method, params })}\n`);
    return next((m) => m.id === my);
  };
  return { next, call, lines };
}

describe('claude sidecar', () => {
  it('says ready, answers calls and refuses unsafe permission modes', async () => {
    const s = start();
    await s.next((m) => m.event === 'ready');
    const dir = mkdtempSync(join(tmpdir(), 'devhub-sidecar-'));
    const list = await s.call('listSessions', { dir });
    expect(Array.isArray(list.result)).toBe(true);
    const bad = await s.call('start', {
      runId: 'r1',
      prompt: 'hi',
      options: { cwd: dir, permissionMode: 'bypassPermissions' },
    });
    expect(String(bad.error)).toContain('permission mode not allowed');
    const unknown = await s.call('nope', {});
    expect(unknown.error).toBeTruthy();
    // stdout carries only protocol lines (every line parsed as JSON above).
    expect(s.lines.every((l) => typeof l === 'object')).toBe(true);
  }, 20_000);

  it('lists the models, and a run starts with and changes to the picked one', async () => {
    const s = start();
    await s.next((m) => m.event === 'ready');
    const cwd = mkdtempSync(join(tmpdir(), 'devhub-sidecar-'));
    const list = (await s.call('models', { options: { cwd } })).result as {
      models: { value: string }[];
      current: unknown;
    };
    expect(list.models.map((m) => m.value)).toContain('small');
    expect(list.current).toEqual({ model: 'fake-large-2', effort: 'medium' });
    // Asking for the list leaves no session behind.
    expect((await s.call('listSessions', { dir: cwd })).result).not.toContainEqual(
      expect.objectContaining({ summary: '' }),
    );

    await s.call('start', {
      runId: 'r1',
      prompt: 'hi',
      options: { cwd, permissionMode: 'default', model: 'small', effort: 'low' },
    });
    const used = await s.next(
      (m) => (m.message as { type?: string } | undefined)?.type === 'devhub_model',
    );
    expect(used.message).toMatchObject({ model: 'fake-small-2', effort: 'low' });
    const now = await s.call('setModel', { runId: 'r1', model: 'large' });
    expect(now.result).toEqual({ model: 'fake-large-2', effort: 'low' });
    const bad = await s.call('setModel', { runId: 'r1', model: 'nope' });
    expect(String(bad.error)).toContain('not found');
  }, 20_000);

  it('tells every chat to ask with buttons, on top of the prompt of Claude Code', async () => {
    const s = start();
    await s.next((m) => m.event === 'ready');
    const cwd = mkdtempSync(join(tmpdir(), 'devhub-sidecar-'));
    const options = { cwd, permissionMode: 'default' };
    await s.call('start', { runId: 'r1', prompt: 'system prompt', options });
    const said = await s.next((m) => (m.message as { type?: string })?.type === 'assistant');
    expect(JSON.stringify(said)).toContain('Added: You are running inside DevHub');
    expect(JSON.stringify(said)).toContain('AskUserQuestion');
  }, 20_000);

  it('takes a message with a line separator inside', async () => {
    const s = start();
    await s.next((m) => m.event === 'ready');
    const r = await s.call('no\u2028such', {});
    expect(r.error).toBe('unknown method no\u2028such');
  }, 20_000);

  it('writes one text without tools or settings, and says why it could not', async () => {
    const s = start();
    await s.next((m) => m.event === 'ready');
    const ask = (notes: string) =>
      s.call('text', {
        options: { cwd: tmpdir() },
        system: 'Sum up',
        model: 'sonnet',
        prompt: JSON.stringify([{ n: 1, notes }]),
      });
    const r = String((await ask('a note')).result);
    expect(r).toContain('Problem of 1');
    expect(r).not.toContain('WITH TOOLS');
    expect((await ask('FAIL')).error).toBe('usage limit reached');
  });
});
