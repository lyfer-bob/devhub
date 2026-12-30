// DEV/TEST ONLY: serves the in-memory fakes (Notion, Google, GitHub) over HTTP on 127.0.0.1 so
// the Rust core under test and the Playwright specs share one fake state during E2E. Never shipped.
//
//   /notion/*  → https://api.notion.com/*      /google/* → https://fake-google.test/*
//   /github/*  → https://api.github.com/*        /telegram/* → https://api.telegram.org/*
// Prints `FAKES_READY <port>` when listening.
import { createServer } from 'node:http';
import { createFakeNotion } from './notion';
import { createFakeGoogle } from './google';
import { createFakeGitHub } from './github';
import { createFakeTelegram, FAKE_OWNER, FAKE_STRANGER } from './telegram';

type Fetch = (url: string, init?: RequestInit) => Promise<Response>;

// DEVHUB_TODAY (tests, screenshots) pins the fakes' relative dates: leave / OT on the weekdays
// before it, meetings around it.
const pinned = process.env.DEVHUB_TODAY;
const day = (time: string) => (pinned ? { today: new Date(`${pinned}T${time}`) } : {});
const notion = createFakeNotion(day('15:00:00'));
const google = createFakeGoogle(day('13:20:00'));
const github = createFakeGitHub();
const telegram = createFakeTelegram({
  pollWaitMs: Number(process.env.DEVHUB_FAKE_TG_POLL_MS ?? 300),
});
const who = (f: unknown) => (f === 'stranger' ? FAKE_STRANGER : FAKE_OWNER);
const routes: [string, string, Fetch][] = [
  ['/notion/', 'https://api.notion.com/', notion.fetch as Fetch],
  ['/google/', 'https://fake-google.test/', google.fetch as Fetch],
  ['/github/', 'https://api.github.com/', github.fetch as Fetch],
  ['/telegram/', 'https://api.telegram.org/', telegram.fetch as unknown as Fetch],
];

const server = createServer((req, res) => {
  const chunks: Buffer[] = [];
  req.on('data', (c: Buffer) => chunks.push(c));
  req.on('end', () => {
    void (async () => {
      const path = req.url ?? '/';
      const raw = chunks.length ? Buffer.concat(chunks) : undefined;
      // Multipart (Telegram sendDocument) stays binary; everything else is JSON text.
      const multipart = (req.headers['content-type'] ?? '').startsWith('multipart/');
      const body = raw && !multipart ? raw.toString('utf8') : raw;
      // Test controls (Rust integration tests): inspect and change the fake state.
      if (path.startsWith('/_control/')) {
        const b = body ? (JSON.parse(body.toString()) as Record<string, unknown>) : {};
        const send = (v: unknown) =>
          res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify(v));
        if (path === '/_control/notion/calls') return send(notion.calls);
        if (path === '/_control/notion/touch') {
          notion.touch(String(b.id), b.props as Record<string, unknown>);
          return send({ ok: true });
        }
        if (path === '/_control/notion/body') {
          notion.writeBody(String(b.id), String(b.by), String(b.at));
          return send({ ok: true });
        }
        if (path === '/_control/notion/trash') {
          const p = notion.pages.get(String(b.id));
          if (p) p.in_trash = true;
          return send({ ok: !!p });
        }
        if (path === '/_control/notion/page') return send(notion.pages.get(String(b.id)) ?? null);
        if (path === '/_control/notion/token') return send(notion.token);
        if (path === '/_control/notion/add')
          return send(notion.addPage(String(b.ds), b.props as never));
        if (path === '/_control/notion/picture') {
          const bytes = Buffer.from(String(b.base64), 'base64');
          notion.addPicture(String(b.title), String(b.name), String(b.type), bytes);
          return send({ ok: true });
        }
        // A board as big as a real team's: `n` finished tasks, spread over `people`.
        if (path === '/_control/notion/many') {
          const people = b.people as string[];
          for (let i = 0; i < Number(b.n); i++)
            notion.addPage(String(b.ds), {
              Name: { title: [{ type: 'text', text: { content: `Old task ${i}` } }] },
              Status: { status: { id: 'st-done' } },
              Assignee: { people: [{ id: people[i % people.length] }] },
            });
          return send({ ok: true });
        }
        if (path === '/_control/google/calls') return send(google.calls);
        if (path === '/_control/google/revoked') return send(google.revoked);
        if (path === '/_control/google/put') {
          google.put(b);
          return send({ ok: true });
        }
        if (path === '/_control/google/remove') {
          google.remove(String(b.id));
          return send({ ok: true });
        }
        if (path === '/_control/google/expire') {
          google.expireSyncToken();
          return send({ ok: true });
        }
        if (path === '/_control/github/calls') return send(github.calls);
        // The phone side of the fake Telegram.
        if (path === '/_control/telegram/say') {
          telegram.say(String(b.text), who(b.from), Number(b.secondsAgo ?? 0));
          return send({ ok: true });
        }
        if (path === '/_control/telegram/photo') {
          telegram.photo(String(b.text), who(b.from));
          return send({ ok: true });
        }
        if (path === '/_control/telegram/break') {
          telegram.breaks(String(b.method), Number(b.times), String(b.text ?? ''));
          return send({ ok: true });
        }
        if (path === '/_control/telegram/busy') {
          telegram.busy();
          return send({ ok: true });
        }
        if (path === '/_control/telegram/tap') {
          telegram.tap(String(b.data), Number(b.messageId), who(b.from));
          return send({ ok: true });
        }
        if (path === '/_control/telegram/sent')
          return send(telegram.to(Number(b.chatId ?? FAKE_OWNER.id)));
        if (path === '/_control/telegram/all') return send(telegram.sent);
        if (path === '/_control/telegram/polls') return send(telegram.polls);
        if (path === '/_control/telegram/commands') return send(telegram.commands);
        if (path === '/_control/telegram/chat') {
          // A message from the owner in a group chat (must be refused).
          telegram.group(String(b.text), who(b.from));
          return send({ ok: true });
        }
        res.writeHead(404).end();
        return;
      }
      // Notion's file host (signed S3 links in real life): no auth header, plain bytes.
      if (path.startsWith('/files/')) {
        const f = notion.file(decodeURIComponent(path.slice(7).split(/[?#]/)[0]!));
        if (!f) return res.writeHead(404).end();
        return res.writeHead(200, { 'content-type': f.type }).end(Buffer.from(f.bytes));
      }
      const hit = routes.find(([p]) => path.startsWith(p));
      if (!hit) {
        res.writeHead(404).end();
        return;
      }
      const [prefix, base, f] = hit;
      const headers = new Headers();
      for (const [k, v] of Object.entries(req.headers))
        if (typeof v === 'string' && k !== 'host' && k !== 'content-length') headers.set(k, v);
      try {
        const r = await f(base + path.slice(prefix.length), {
          method: req.method ?? 'GET',
          headers,
          ...(body !== undefined ? { body } : {}),
        });
        const out = Buffer.from(await r.arrayBuffer());
        const h: Record<string, string> = {};
        r.headers.forEach((v, k) => (h[k] = v));
        res.writeHead(r.status, h).end(out);
      } catch (err) {
        res.writeHead(500, { 'content-type': 'text/plain' }).end((err as Error).message);
      }
    })();
  });
});
// Tests: exit when the parent closes our stdin (no orphans if a test run is killed).
if (process.env.DEVHUB_FAKES_STDIN_EXIT) {
  process.stdin.on('end', () => process.exit(0));
  process.stdin.resume();
}
const port = Number(process.env.DEVHUB_FAKES_PORT ?? 0);
server.listen(port, '127.0.0.1', () => {
  const a = server.address();
  notion.filesBase = `http://127.0.0.1:${typeof a === 'object' && a ? a.port : port}/files/`;
  console.log(`FAKES_READY ${typeof a === 'object' && a ? a.port : port}`);
});
