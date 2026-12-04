#!/usr/bin/env python3
"""Minimal stand-in for the claude and codex CLIs (BENCH ONLY); installed under both names.
Same shape as the mock in scripts/test-history-search.py: answers version/help probes and
a codex app-server that lists nothing, so agentview enables both providers and reads their
history only through the copied search indices."""
import json, os, socket, sys, threading
provider = os.path.basename(sys.argv[0])
args = sys.argv[1:]
if provider == 'codex' and args[:2] == ['app-server', '--listen']:
    path = args[2][len('unix://'):]
    server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    server.bind(path); os.chmod(path, 0o600); server.listen()
    def handle(conn):
        with conn, conn.makefile('rwb') as stream:
            for raw in stream:
                message = json.loads(raw)
                if 'id' not in message: continue
                method = message.get('method')
                if method == 'initialize': result = {'userAgent': 'mock/1'}
                elif method in ('thread/list', 'model/list'): result = {'data': [], 'nextCursor': None}
                elif method == 'thread/loaded/list': result = {'data': []}
                else: result = {}
                stream.write((json.dumps({'id': message['id'], 'result': result}) + '\n').encode()); stream.flush()
    while True:
        conn, _ = server.accept()
        threading.Thread(target=handle, args=(conn,), daemon=True).start()
elif '--version' in args: print('1.99.0')
elif provider == 'claude' and args[:1] == ['agents']: print('[]')
elif '--help' in args: print('Models: sonnet, opus, haiku')
else: print('{}')
