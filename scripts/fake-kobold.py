# SPDX-License-Identifier: AGPL-3.0-or-later
"""A stand-in KoboldCpp for checking a live server without a model.

python3 scripts/fake-kobold.py [port] [seconds per token]

Streams REPLY a few characters at a time, slowly enough to look at a reply
while it streams. web/scripts/format-check.cjs expects this exact REPLY.
Approve http://127.0.0.1:<port> (POST /api/endpoints/approve) and add it as
a connection (POST /api/connections) before generating.
"""
import json, sys, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
REPLY = '*She leans in, **very** close.* "I never **said** that," *she laughs.* "Not *once*."'
class H(BaseHTTPRequestHandler):
    def _j(self, o):
        b = json.dumps(o).encode(); self.send_response(200)
        self.send_header('Content-Type', 'application/json'); self.send_header('Content-Length', str(len(b))); self.end_headers(); self.wfile.write(b)
    def log_message(self, *a): pass
    def do_GET(self):
        p = self.path
        if p.startswith('/api/extra/version'): return self._j({'result': 'KoboldCpp', 'version': '1.80'})
        if p.startswith('/api/v1/model'): return self._j({'result': 'koboldcpp/fake-model'})
        if p.startswith('/api/extra/true_max_context_length'): return self._j({'value': 8192})
        self.send_response(404); self.end_headers()
    def do_POST(self):
        n = int(self.headers.get('Content-Length', 0)); self.rfile.read(n)
        p = self.path
        if p.startswith('/api/extra/tokencount'): return self._j({'value': 10})
        if p.startswith('/api/extra/abort'): return self._j({'success': True})
        if p.startswith('/api/extra/generate/stream'):
            self.send_response(200); self.send_header('Content-Type', 'text/event-stream'); self.end_headers()
            step = float(sys.argv[2]) if len(sys.argv) > 2 else 0.15
            for i in range(0, len(REPLY), 3):
                self.wfile.write(f'event: message\ndata: {json.dumps({"token": REPLY[i:i+3]})}\n\n'.encode()); self.wfile.flush(); time.sleep(step)
            self.wfile.write(f'event: message\ndata: {json.dumps({"token": "", "finish_reason": "stop"})}\n\n'.encode()); self.wfile.flush()
            return
        self.send_response(404); self.end_headers()
ThreadingHTTPServer(('127.0.0.1', int(sys.argv[1]) if len(sys.argv) > 1 else 5099), H).serve_forever()
