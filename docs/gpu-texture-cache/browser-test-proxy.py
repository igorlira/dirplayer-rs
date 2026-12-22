#!/usr/bin/env python3
"""Import-map adapter for the wasm-bindgen browser test runner.
Run from the repository root after starting the runner on port 8000.
Maps the normal JS API package without changing production imports.
"""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.request import Request, urlopen

ROOT = Path(__file__).resolve().parents[2]

class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        self.forward()

    def do_POST(self):
        self.forward()

    def forward(self):
        if self.path == '/dirplayer-js-api.js':
            data = (ROOT / 'dirplayer-js-api/index.js').read_bytes()
            content_type = 'text/javascript'
            status = 200
        else:
            length = int(self.headers.get('Content-Length', 0))
            body = self.rfile.read(length) if length else None
            request = Request('http://127.0.0.1:8000' + self.path, data=body, method=self.command)
            with urlopen(request) as response:
                status = response.status
                content_type = response.headers.get('Content-Type', 'application/octet-stream')
                data = response.read()
            if self.path == '/':
                mapping = b'<script type="importmap">{"imports":{"dirplayer-js-api":"/dirplayer-js-api.js"}}</script>'
                data = data.replace(b'<head>', b'<head>' + mapping, 1)
        self.send_response(status)
        self.send_header('Content-Type', content_type)
        self.send_header('Content-Length', str(len(data)))
        self.end_headers()
        self.wfile.write(data)

if __name__ == '__main__':
    print('Browser tests: http://127.0.0.1:3101', flush=True)
    ThreadingHTTPServer(('127.0.0.1', 3101), Handler).serve_forever()
