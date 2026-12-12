"""Capture the actual C++ byte stream on a disposable native IPC endpoint."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
from tempfile import TemporaryDirectory
from uuid import uuid4


def endpoint_for(folder):
    if os.name == 'nt':
        return r'\\.\pipe\agent-buddy-test-' + uuid4().hex
    return str(Path(folder, 'wire.sock'))


@contextmanager
def server(endpoint):
    if os.name != 'nt':
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as listener:
            listener.bind(endpoint)
            listener.listen(1)
            listener.settimeout(5)

            @contextmanager
            def accept():
                conn, _ = listener.accept()
                with conn, conn.makefile('rb') as stream:
                    conn.settimeout(5)
                    yield stream
            yield accept
        return

    import ctypes as c
    from ctypes import wintypes as w
    import msvcrt

    kernel = c.WinDLL('kernel32', use_last_error=True)
    create = kernel.CreateNamedPipeW
    create.argtypes = [w.LPCWSTR] + [w.DWORD] * 6 + [w.LPVOID]
    create.restype = w.HANDLE
    connect = kernel.ConnectNamedPipe
    connect.argtypes = [w.HANDLE, w.LPVOID]
    connect.restype = w.BOOL
    handle = create(endpoint, 3, 0, 1, 65536, 65536, 0, None)  # duplex, byte mode
    if handle == w.HANDLE(-1).value:
        raise c.WinError(c.get_last_error())
    with os.fdopen(msvcrt.open_osfhandle(handle, os.O_RDONLY | os.O_BINARY), 'rb') as stream:
        @contextmanager
        def accept():
            if not connect(handle, None) and c.get_last_error() != 535:  # ERROR_PIPE_CONNECTED
                raise c.WinError(c.get_last_error())
            yield stream
        yield accept


def check_resolution(exe, folder, endpoint):
    base = {k: v for k, v in os.environ.items() if not k.startswith(('AGENT_BUDDY_', 'DCC_BUDDY_'))}

    def resolve(expected, disabled=False, **env):
        actual = subprocess.check_output([exe, 'resolve'], env={**base, **env}, encoding='utf-8', timeout=5)
        assert actual == f'{expected}\n{int(disabled)}', repr(actual)

    resolve(endpoint, AGENT_BUDDY_ENDPOINT=f' {endpoint} ', DCC_BUDDY_ENDPOINT='unused',
            AGENT_BUDDY_DISABLE='0', DCC_BUDDY_DISABLE='true')
    resolve(endpoint, True, AGENT_BUDDY_ENDPOINT='\u3000', DCC_BUDDY_ENDPOINT=endpoint,
            AGENT_BUDDY_DISABLE='\u2009', DCC_BUDDY_DISABLE=' YeS ')
    resolve(endpoint, True, DCC_BUDDY_ENDPOINT=endpoint, DCC_BUDDY_DISABLE=' ON ')
    if os.name == 'nt':
        resolve(r'\\.\pipe\agent-buddy-v1')
    else:
        for key in ('HOME', 'USERPROFILE', 'XDG_RUNTIME_DIR'):
            env = dict(HOME='', USERPROFILE='', XDG_RUNTIME_DIR='', TMPDIR=folder)
            env[key] = folder + '/'
            resolve(folder + '/.dcc-mcp/buddy.sock', **env)
        resolve(folder + '/dcc-mcp/buddy.sock', HOME='', USERPROFILE='', XDG_RUNTIME_DIR='', TMPDIR=folder)
        long_path = '/' + 'é' * 52  # 105 UTF-8 bytes
        digest = 0xcbf29ce484222325
        for byte in long_path.encode():
            digest = ((digest ^ byte) * 0x100000001b3) & ((1 << 64) - 1)
        short = f'/agent-buddy-{digest:016x}.sock'
        resolve(folder + short, TMPDIR=folder, AGENT_BUDDY_ENDPOINT=long_path)
        resolve('/tmp' + short, TMPDIR='/' + 't' * 90, AGENT_BUDDY_ENDPOINT=long_path)


def run(exe):
    with TemporaryDirectory() as folder:
        endpoint = endpoint_for(folder)
        check_resolution(exe, folder, endpoint)
        env = {**os.environ, 'AGENT_BUDDY_ENDPOINT': endpoint, 'DCC_BUDDY_ENDPOINT': 'unused',
               'AGENT_BUDDY_DISABLE': '0', 'DCC_BUDDY_DISABLE': 'true'}
        with server(endpoint):
            subprocess.run([exe, 'noop'], env={**env, 'AGENT_BUDDY_DISABLE': '1'}, check=True, timeout=5)
        if os.name != 'nt':
            Path(endpoint).unlink()
        with server(endpoint) as accept:
            p = subprocess.Popen([exe, 'send'], stdin=subprocess.PIPE, env=env)
            try:
                with accept() as stream:
                    frames = [json.loads(stream.readline()) for _ in range(16)]
            except BaseException:
                p.kill()
                p.wait()
                raise
        try:
            p.communicate(b'closed\n', timeout=5)
            assert p.returncode == 0, p.returncode
        finally:
            if p.poll() is None:
                p.kill()
            p.wait()
    subprocess.run([exe, 'noop'], env=env, check=True, timeout=5)
    events = [
        dict(type='session_start', session='test', role='code', label='Count "lines"\n书', parent='lead', dcc_type='cli'),
        dict(type='status', session='test', status='busy', detail='working', progress=0.5),
        dict(type='status', session='test', status='idle'),
        dict(type='orav', session='test', phase='act'),
        dict(type='orav', session='test', phase='verify', ok=False, detail='failed'),
        dict(type='spotlight', active=False),
        dict(type='express', session='test', gesture='wave', text='hello'),
        dict(type='express', session='test', gesture='cheer'),
        dict(type='express', session='test', gesture='wave', text='done thinking'),
        dict(type='interaction', session='test',
             kind={'kind': 'click', 'button': 'left'},
             target={'hwnd': 4242, 'label': 'OK'}, phase='begin'),
        dict(type='focus', session='test', target={'hwnd': 4242}),
        dict(type='spotlight', active=True, focus_hwnd=4242, blur_hwnds=[1, 2]),
        dict(type='session_end', session='test'),
    ]
    expected = [dict(cmd='emit', protocol_version=2, event=e) for e in events]
    expected[2:2] = [
        dict(cmd='emit', protocol_version=2, tool_kind=kind,
             event=dict(type='status', session='test', status=status))
        for kind, status in [('mcp', 'busy'), ('cua', 'search')]
    ]
    assert frames == expected + [dict(cmd='restore_overlay', protocol_version=2, token=42)], frames


if __name__ == '__main__':
    run(sys.argv[1])
