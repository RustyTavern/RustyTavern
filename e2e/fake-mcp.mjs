// SPDX-License-Identifier: AGPL-3.0-or-later
// An MCP server with two tools for the end-to-end tests. `startFakeMcp()`
// serves it at an address; `node fake-mcp.mjs` speaks over standard input and
// output, as a program does.

import http from 'node:http';
import readline from 'node:readline';
import { pathToFileURL } from 'node:url';

const VERSION = '2025-06-18';
const text = { type: 'object', properties: { text: { type: 'string' } }, required: ['text'] };
const TOOLS = [
  { name: 'shout', title: 'Shout', description: 'Repeats the text in capitals.', inputSchema: text },
  { name: 'reverse', title: 'Reverse', description: 'Turns the text around.', inputSchema: text },
];

/** The answer to one message, or null for a notification. */
export function answer(message) {
  if (message.id === undefined) return null;
  const ok = (result) => ({ jsonrpc: '2.0', id: message.id, result });
  const { method, params } = message;
  if (method === 'initialize') {
    return ok({ protocolVersion: VERSION, capabilities: { tools: {} }, serverInfo: { name: 'fake-mcp', version: '1.0.0' } });
  }
  if (method === 'tools/list') return ok({ tools: TOOLS });
  if (method === 'tools/call') {
    const said = String(params.arguments.text);
    const out = params.name === 'shout' ? said.toUpperCase() : [...said].reverse().join('');
    return ok({ content: [{ type: 'text', text: out }] });
  }
  return { jsonrpc: '2.0', id: message.id, error: { code: -32601, message: 'Method not found' } };
}

/**
 * @param {{ key?: string }} [options] A key it wants as a bearer token.
 * @returns {Promise<{ url: string, calls: string[], close: () => Promise<void> }>}
 */
export async function startFakeMcp({ key } = {}) {
  const calls = [];
  const server = http.createServer(async (req, res) => {
    let body = '';
    for await (const chunk of req) body += chunk;
    if (key && req.headers.authorization !== `Bearer ${key}`) return res.writeHead(401).end();
    if (req.method !== 'POST') return res.writeHead(405).end();
    const message = JSON.parse(body);
    if (message.method === 'tools/call') calls.push(message.params.name);
    const reply = answer(message);
    if (!reply) return res.writeHead(202).end();
    res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify(reply));
  });
  await new Promise((done) => server.listen(0, '127.0.0.1', done));
  return {
    url: `http://127.0.0.1:${server.address().port}/mcp`,
    calls,
    close: () =>
      new Promise((done) => {
        server.close(() => done());
        server.closeAllConnections();
      }),
  };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  for await (const line of readline.createInterface({ input: process.stdin })) {
    const reply = answer(JSON.parse(line));
    if (reply) process.stdout.write(`${JSON.stringify(reply)}\n`);
  }
}
