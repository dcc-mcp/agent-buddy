"""Prove the Rust daemon reduces actual CLI traffic over native local IPC."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
from tempfile import TemporaryDirectory
import time

from wire import endpoint_for


@contextmanager
def connect(endpoint):
    if os.name == 'nt':
        with open(endpoint, 'r+b', buffering=0) as pipe:
            yield pipe
    else:
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as client:
            client.settimeout(2)
            client.connect(endpoint)
            with client.makefile('rwb', buffering=0) as stream:
                yield stream


def query(endpoint, daemon, event_count):
    deadline = time.monotonic() + 5
    while time.monotonic() < deadline:
        if daemon.poll() is not None:
            raise AssertionError(f'daemon exited: {daemon.returncode}')
        try:
            with connect(endpoint) as stream:
                stream.write(b'{"cmd":"query","protocol_version":2,"token":9}\n')
                line = stream.readline()
            ack = json.loads(line)
            assert ack['token'] == 9 and ack['snapshot']['protocol_version'] == 2, ack
            events = [entry['event'] for entry in ack['snapshot']['recent_events']]
            if len(events) >= event_count:
                return events
        except OSError:
            pass  # Windows may not have created the replacement pipe instance yet.
        time.sleep(0.025)
    raise AssertionError(f'timed out waiting for {event_count} events on {endpoint}')


def run(daemon, exe):
    with TemporaryDirectory() as folder:
        endpoint = endpoint_for(folder)
        env = {**os.environ, 'HOME': folder, 'USERPROFILE': folder,
               'AGENT_BUDDY_ENDPOINT': endpoint, 'AGENT_BUDDY_DISABLE': '0'}
        p = subprocess.Popen([daemon, 'daemon', '--headless', '--no-guardian', '--http-addr', '127.0.0.1:0'], env=env)
        try:
            assert query(endpoint, p, 0) == []
            good = Path(folder, 'private-name.txt')
            good.write_text('one\ntwo\nthree', encoding='utf-8')
            total_events = 0
            for args, expected, end_status, partial in [
                ([good], (0, 'files=1 lines=3\n', ''), 'done', 1.0),
                ([good, Path(folder, 'missing')], (1, '', 'Could not read input 2\n'), 'failed', 0.5),
            ]:
                for mode in ('0', '1'):
                    cli = subprocess.run([exe, *args], env={**env, 'AGENT_BUDDY_DISABLE': mode},
                                         capture_output=True, text=True, timeout=5)
                    assert (cli.returncode, cli.stdout, cli.stderr) == expected, cli
                events = query(endpoint, p, total_events + 6)[total_events:]
                total_events += 6
                session = events[0]['session']
                assert session.startswith('native-reader-') and all(e['session'] == session for e in events)
                assert events == [
                    dict(type='session_start', session=session, role='code', label='Count text lines'),
                    dict(type='orav', session=session, phase='act'),
                    dict(type='status', session=session, status='busy', detail='Reading files', progress=0),
                    dict(type='status', session=session, status='busy', detail='Reading files', progress=partial),
                    dict(type='status', session=session, status=end_status, progress=partial,
                         detail='Count complete' if end_status == 'done' else 'Could not read input'),
                    dict(type='session_end', session=session),
                ], events
        finally:
            p.terminate()
            p.wait(timeout=5)


if __name__ == '__main__':
    run(*sys.argv[1:])
