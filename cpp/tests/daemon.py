"""Exercise a real instrumented CLI, the Rust daemon, and its passive SSE feed."""
from http.client import HTTPConnection
import json
import os
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory


def run(daemon, exe):
    # OS-allocated loopback ports; don't guess a port or attach to an existing service.
    p = subprocess.Popen([daemon, '--endpoint', 'tcp://127.0.0.1:0', '--http', '127.0.0.1:0'],
                         stderr=subprocess.PIPE, text=True)
    try:
        listeners = dict(re.findall(r'(http|tcp)://127\.0\.0\.1:(\d+)',
                                    p.stderr.readline() + p.stderr.readline()))
        http = HTTPConnection('127.0.0.1', int(listeners['http']), timeout=5)
        env = {**os.environ, 'AGENT_BUDDY_DISABLE': '0',
               'AGENT_BUDDY_ENDPOINT': 'tcp://127.0.0.1:' + listeners['tcp']}
        try:
            http.request('GET', '/v1/events')
            with http.getresponse() as stream, TemporaryDirectory() as folder:
                assert stream.status == 200
                good = Path(folder, 'private-name.txt')
                good.write_text('one\ntwo\nthree', encoding='utf8')
                for inputs, result, out, err, counts, states in [
                    ([good], 0, 'files=1 lines=3\n', '', [0, 1, 1], ['running', 'running', 'succeeded']),
                    ([good, Path(folder, 'missing')], 1, '', 'Could not read input 2\n', [0, 1, 1], ['running', 'running', 'failed']),
                ]:
                    for mode in ('0', '1'):
                        cli = subprocess.run([exe, *inputs], env={**env, 'AGENT_BUDDY_DISABLE': mode},
                                             capture_output=True, text=True, timeout=5)
                        assert (cli.returncode, cli.stdout, cli.stderr) == (result, out, err), cli
                    events = []
                    while len(events) < len(states) + 1:
                        line = stream.readline()
                        assert line, 'SSE disconnected'
                        if line.startswith(b'data: '):
                            events.append(json.loads(line[6:]))
                    agent = 'native-reader'
                    assert events[0] == dict(type='action', agent_id=agent, source='cli', kind='command', label='Count text lines'), events
                    assert events[1:] == [dict(type='progress', agent_id=agent, task_id='count-lines',
                                               completed=n, total=len(inputs), unit='files', status=s)
                                          for n, s in zip(counts, states)], events
        finally:
            http.close()
        snapshot = HTTPConnection('127.0.0.1', int(listeners['http']), timeout=5)
        try:
            snapshot.request('GET', '/v1/snapshot')
            assert json.load(snapshot.getresponse())['events_processed'] == 8
        finally:
            snapshot.close()
    finally:
        p.terminate()
        p.wait(timeout=5)


if __name__ == '__main__':
    run(*sys.argv[1:])
