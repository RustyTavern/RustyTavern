// SPDX-License-Identifier: AGPL-3.0-or-later
// A stand-in KoboldCpp for browser tests: answers the probe and streams a
// fixed reply a few characters at a time, slowly enough to look at a reply
// while it streams.
import { createServer, type Server } from 'node:http';

export interface FakeKobold {
  url: string;
  close(): Promise<void>;
}

export async function startFakeKobold(port: number, reply: string, msPerToken = 60): Promise<FakeKobold> {
  const json = (res: import('node:http').ServerResponse, body: unknown) => {
    res.writeHead(200, { 'content-type': 'application/json' });
    res.end(JSON.stringify(body));
  };
  const server: Server = createServer((req, res) => {
    const path = req.url ?? '';
    req.resume();
    if (path.startsWith('/api/extra/version')) return json(res, { result: 'KoboldCpp', version: '1.80' });
    if (path.startsWith('/api/v1/model')) return json(res, { result: 'koboldcpp/fake-model' });
    if (path.startsWith('/api/extra/true_max_context_length')) return json(res, { value: 8192 });
    if (path.startsWith('/api/extra/tokencount')) return json(res, { value: 10 });
    if (path.startsWith('/api/extra/abort')) return json(res, { success: true });
    if (path.startsWith('/api/extra/generate/stream')) {
      res.writeHead(200, { 'content-type': 'text/event-stream' });
      let at = 0;
      const tick = setInterval(() => {
        if (res.destroyed) return clearInterval(tick);
        if (at >= reply.length) {
          clearInterval(tick);
          res.end(`event: message\ndata: ${JSON.stringify({ token: '', finish_reason: 'stop' })}\n\n`);
          return;
        }
        res.write(`event: message\ndata: ${JSON.stringify({ token: reply.slice(at, at + 3) })}\n\n`);
        at += 3;
      }, msPerToken);
      return;
    }
    res.writeHead(404).end();
  });
  await new Promise<void>((ok) => server.listen(port, '127.0.0.1', ok));
  return {
    url: `http://127.0.0.1:${port}`,
    close: () => new Promise<void>((ok) => server.close(() => ok())),
  };
}
