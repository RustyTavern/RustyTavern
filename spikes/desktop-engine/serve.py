# SPDX-License-Identifier: AGPL-3.0-or-later
"""Spike: serve web/dist and append POST /result bodies to results-stress.jsonl."""
import http.server, os, sys
ROOT = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(ROOT, 'results-stress.jsonl')
class H(http.server.SimpleHTTPRequestHandler):
    def __init__(self, *a, **k): super().__init__(*a, directory=os.path.join(ROOT, 'web', 'dist'), **k)
    def log_message(self, *a): pass
    def do_POST(self):
        body = self.rfile.read(int(self.headers.get('Content-Length', 0)))
        with open(OUT, 'ab') as f: f.write(body + b'\n')
        self.send_response(204); self.end_headers()
http.server.ThreadingHTTPServer(('127.0.0.1', int(sys.argv[1]) if len(sys.argv) > 1 else 5199), H).serve_forever()
