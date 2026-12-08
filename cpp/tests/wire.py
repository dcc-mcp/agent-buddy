"""Check native JSONL with an independent parser, then disconnect the peer."""
import json
import os
import socket
import struct
import subprocess
import sys


def run(exe):
    with socket.socket() as server:
        server.bind(('127.0.0.1', 0))
        server.listen(1)
        server.settimeout(5)
        endpoint = 'tcp://127.0.0.1:' + str(server.getsockname()[1])
        p = subprocess.Popen([exe, endpoint], stdin=subprocess.PIPE, text=True,
                             env={**os.environ, 'AGENT_BUDDY_DISABLE': '0'})
        try:
            conn, _ = server.accept()
            with conn, conn.makefile('rb') as stream:
                conn.settimeout(5)
                frames = [json.loads(stream.readline()) for _ in range(5)]
                # Abortive close prevents a successful final send from being
                # mistaken for an acknowledged event. Never alter process signals.
                fmt = 'HH' if os.name == 'nt' else 'ii'
                conn.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack(fmt, 1, 0))
            p.communicate('closed\n', timeout=5)
            assert p.returncode == 0, p.returncode
        finally:
            if p.poll() is None:
                p.kill()
            p.wait()
    expected = [
        dict(type='action', agent_id='pointer', source='cua', kind='click',
             label='Click "OK"\n', target=dict(x=0.01234567890123456, y=1)),
        dict(type='action', agent_id='worker', source='mcp', kind='tool_call'),
        dict(type='progress', agent_id='worker', task_id='scan', completed=2**64 - 1, status='running'),
        dict(type='progress', agent_id='worker', task_id='scan', completed=0, total=0, status='succeeded', unit='files'),
        dict(type='progress', agent_id='worker', task_id='scan', completed=1, total=2, status='failed'),
    ]
    assert frames == [dict(cmd='emit', protocol_version=1, event=e) for e in expected], frames


if __name__ == '__main__':
    run(sys.argv[1])
