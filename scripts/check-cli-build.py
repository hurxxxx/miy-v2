#!/usr/bin/env python3
"""Real CLI server-build recovery against an isolated loopback fault fixture.

Validates source transfer, provenance, journals and direct-image deploy without
executing Docker or language tools. Actual worker builds are validated separately.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timedelta, timezone
import hashlib
from http.server import BaseHTTPRequestHandler
import importlib.util
import io
import json
import os
from pathlib import Path
import signal
import shutil
import socket
import subprocess
import tarfile
import tempfile
import threading
from types import SimpleNamespace
from urllib.parse import parse_qs, urlsplit
from urllib.request import Request, urlopen
import uuid
import time

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location('cli_output_contract', Path(__file__).with_name('check-cli-output.py'))
output_contract = importlib.util.module_from_spec(spec)
spec.loader.exec_module(output_contract)
PROJECT_CLI = Path('.miy-tools') / ('miy.exe' if os.name == 'nt' else 'miy')
USER = 'fixture-developer'
APP_KEY = 'remote-build-fixture'
INSTANCE = uuid.uuid4()
APP = f'i-{INSTANCE.hex}'
TARGET = {'appId': APP, 'appKey': APP_KEY, 'appInstanceId': str(INSTANCE), 'ownerSubject': USER}
PEER_INSTANCE = uuid.uuid4()
PEER = {'appId': f'i-{PEER_INSTANCE.hex}', 'appKey': APP_KEY, 'appInstanceId': str(PEER_INSTANCE), 'ownerSubject': 'fixture-peer'}
ACCESS = 'miy_access_' + 'a' * 48
REFRESH = 'miy_refresh_' + 'r' * 48
DEVICE = 'miy_device_' + 'd' * 48
SECRET = 'fixture-secret-must-not-upload'
IMAGE = 'sha256:' + 'a' * 64
COMMAND_TIMEOUT = 120


def require(condition, message):
    if not condition:
        raise AssertionError(message)


def component_fixture(project):
    source = ROOT / 'registry/components/ui/1.0.1'
    metadata = json.loads((source / 'component.json').read_text(encoding='utf-8'))
    files = {name: (source / name).read_text(encoding='utf-8') for name in sorted(metadata['files'])}
    package = {key: metadata[key] for key in ['protocol', 'name', 'version', 'description', 'uiContract', 'bundleVersions']}
    package['files'] = files
    digest = hashlib.sha256(json.dumps(package, ensure_ascii=False, separators=(',', ':')).encode()).hexdigest()
    entry = {key: package[key] for key in ['version', 'description', 'uiContract', 'bundleVersions']}
    entry.update(sha256=digest, files={name: hashlib.sha256(text.encode()).hexdigest() for name, text in files.items()})
    for name, text in files.items():
        path = project / 'platform-components/ui' / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding='utf-8', newline='\n')
    (project / 'platform-components/miy.components.lock.json').write_text(json.dumps({
        'protocol': metadata['protocol'], 'registry': 'http://localhost:18000', 'components': {'ui': entry},
    }), encoding='utf-8', newline='\n')


def check_legacy_core(cli, session_file):
    """Exercise a released, unmodified CLI with a disposable core-issued session."""
    fixture = json.loads(session_file.read_text())
    origin, grant = fixture['origin'], fixture['grant']
    require(urlsplit(origin).hostname == '127.0.0.1' and urlsplit(origin).scheme == 'http',
            'Expected an isolated loopback core')
    os.umask(0o077)
    with tempfile.TemporaryDirectory(prefix='miy-published-cli-') as temporary:
        root = Path(temporary)
        config, project = root / 'cli', root / 'project'
        records = config / 'credentials'
        records.mkdir(parents=True)
        user = grant['userId']
        (config / 'config.json').write_text(json.dumps({
            'version': 1, 'clientId': fixture['clientId'], 'active': 'fixture',
            'contexts': {'fixture': {'origin': origin, 'caFile': None, 'userId': user}},
        }))
        credential = {
            'schemaVersion': 1, 'origin': origin, 'userId': user, 'sessionId': grant['sessionId'],
            'accessToken': grant['accessToken'], 'refreshToken': grant['refreshToken'],
            'expiresAt': int(datetime.now(timezone.utc).timestamp()) + grant['expiresIn'],
            'refreshExpiresAt': int(datetime.fromisoformat(grant['refreshExpiresAt'].replace('Z', '+00:00')).timestamp()),
            'reauthRequired': False,
        }
        key = hashlib.sha256(('session\0' + origin + '\0' + user).encode()).hexdigest()
        (records / (key + '.json')).write_text(json.dumps({
            'version': 1, 'backend': 'unix_file', 'value': json.dumps(credential),
        }))
        env = {'HOME': str(root), 'XDG_CONFIG_HOME': str(root / 'xdg'), 'PATH': os.defpath,
               'MIY_CONFIG_DIR': str(config), 'MIY_CREDENTIAL_BACKEND': 'file',
               'GIT_CONFIG_NOSYSTEM': '1', 'GIT_CONFIG_GLOBAL': os.devnull, 'NO_PROXY': '127.0.0.1'}
        version = subprocess.check_output([cli, '--version'], env=env, cwd=root, text=True).strip()
        require(version == 'miy 0.25.0', 'Supply the published 0.25.0 compatibility baseline')

        def call(*args, cwd=project):
            proc = subprocess.run([cli, '--no-input', '--output', 'json', *args], env=env, cwd=cwd,
                                  stdin=subprocess.DEVNULL, capture_output=True, timeout=60)
            reply = json.loads(proc.stdout)
            code = (reply.get('error') or {}).get('code')
            require(proc.returncode == 0 and reply.get('ok'), f'Published CLI {args[0:2]} failed: {code}')
            return reply['data']

        app = 'published-cli-app'
        call('app', 'init', str(project), '--id', app, '--name', 'Published CLI', cwd=root)
        def mcp_tool(name, args, fail=False, token=grant['accessToken']):
            payload = {'jsonrpc': '2.0', 'id': 1, 'method': 'tools/call',
                       'params': {'name': name, 'arguments': args}}
            req = Request(origin + '/mcp', data=json.dumps(payload).encode(), headers={
                'Authorization': 'Bearer ' + token, 'Content-Type': 'application/json',
                'Accept': 'application/json, text/event-stream', 'MCP-Protocol-Version': '2025-11-25'})
            with urlopen(req, timeout=15) as resp:
                result = json.load(resp)['result']
            require(bool(result.get('isError')) == fail, f'{name} returned an unexpected MCP result: {result}')
            return json.loads(result['content'][0]['text'])
        opened = mcp_tool('register_dev_app', {'appKey': app, 'name': 'Published CLI', 'devVisibility': 'shared', 'legacyCli': True})
        guide = project_mcp_tool(project / PROJECT_CLI, project, env, 'get_api', {'id': 'runtime_request'})
        require('miy app deploy --environment dev' in guide['description'] and 'deploy_dev_build' in guide['description'],
                'The installed project MCP must discover the live dev deployment procedure')
        first = call('app', 'register')
        require(opened['devVisibility'] == 'shared' and first['appInstanceId'] == opened['appInstanceId'],
                'The old CLI must keep the explicitly selected shared app')

        require(first['appId'] == app and call('app', 'register') == first, 'Legacy registration changed target')
        call('app', 'status', '--environment', 'dev')
        call('--app', 'build-audit', 'app', 'status', '--environment', 'dev', cwd=root)
        component_fixture(project)
        for args in [('init', '--quiet'), ('add', '.'), ('commit', '--quiet', '-m', 'CLI regression')]:
            subprocess.run(['git', '-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid',
                            '-c', 'commit.gpgsign=false', *args], env=env, cwd=project, check=True, capture_output=True)
        pin = call('app', 'source-pin')
        build = call('app', 'build', '--no-wait')
        require(build['appId'] == app and build['sourceCommit'] == pin['sourceCommit']
                and build['archiveHash'] == pin['archiveSha256'], 'Legacy source or receipt identity changed')
        require(call('job', 'resume', build['requestId'], '--no-wait')['id'] == build['id']
                and call('job', 'get', build['id'])['id'] == build['id'], 'Legacy journal resumed a different build')
        completed = call('job', 'resume', build['id'], '--environment', 'dev')
        image = completed['imageId']
        target = {'appId': app, 'imageId': image}
        plan = mcp_tool('preview_dev_deployment', target)
        require(plan['canSubmit'] and plan['expectedState']['target']['environment'] == 'dev', 'Developer cannot deploy')
        denied = mcp_tool('deploy_dev_build', {'input': {**plan['input'], 'action':'promote'},
                          'expectedState': plan['expectedState'], 'idempotencyKey':str(uuid.uuid4())}, fail=True)
        require(denied['error']['code'] == 'invalid_dev_deployment', 'MCP accepted non-dev input')
        call('app', 'deploy', '--environment', 'dev', '--dry-run')
        cli_job = call('app', 'deploy', '--environment', 'dev', '--no-wait')
        cli_id = cli_job['id']
        for _ in range(30):
            if mcp_tool('get_dev_deployment', {'id':cli_id})['status'] == 'succeeded':
                break
            time.sleep(.1)
        plan = mcp_tool('preview_dev_deployment', target)
        require(plan['canSubmit'], 'CLI fixture job did not finish')
        reviewed = {'input': plan['input'], 'expectedState': plan['expectedState'], 'idempotencyKey':str(uuid.uuid4())}
        submitted = mcp_tool('deploy_dev_build', reviewed)
        require(submitted['id'] != cli_id and mcp_tool('deploy_dev_build', reviewed)['id'] == submitted['id'],
                'MCP failed to submit a separate, idempotent job')
        require(mcp_tool('get_dev_deployment', {'id':submitted['id']})['status'] == 'queued', 'MCP job missing')
        tester = fixture['testerAccess']
        require(mcp_tool('cancel_dev_job', {'id': submitted['id']}, fail=True, token=tester)['error']['code']
                in ('forbidden', 'not_found'), 'Shared use granted job cancellation')
        cancelled = mcp_tool('cancel_dev_job', {'id': submitted['id']})
        require(cancelled['status'] == 'cancelled', 'Queued dev deployment did not cancel')
        cancelled_job = mcp_tool('get_dev_deployment', {'id': submitted['id']})
        require((cancelled_job['status'], cancelled_job['step'], cancelled_job['errorCode'])
                == ('failed', 'cancelled', 'job_cancelled'), 'Legacy observers lost the cancellation outcome')
        running = {'id': fixture['runningJob']}
        refused = mcp_tool('cancel_dev_job', running, fail=True, token=tester)
        require(refused['error']['code'] == 'job_not_cancellable'
                and mcp_tool('get_dev_deployment', running, token=tester)['status'] == 'running',
                'Claimed job changed when its owner asked to cancel')

        remove_plan = mcp_tool('preview_dev_removal', {'appId': app})
        require(remove_plan['canSubmit'] and remove_plan['requiresConfirmation'] and remove_plan['preservesDatabase'],
                'Removal preview must require confirmation and preserve the dev database')
        removal = {'appId': app, 'expectedState': remove_plan['expectedState'],
                   'idempotencyKey': str(uuid.uuid4()), 'confirmed': True}
        denied = mcp_tool('remove_dev_deployment', {**removal, 'confirmed': False}, fail=True)
        require(denied['error']['code'] == 'confirmation_required', 'MCP accepted an unconfirmed removal')
        wrong_env = {**removal['expectedState'], 'target': {'appId': app, 'environment': 'prod'}}
        denied = mcp_tool('remove_dev_deployment', {**removal, 'expectedState': wrong_env}, fail=True)
        require(denied['error']['code'] == 'invalid_dev_removal', 'MCP accepted a prod removal target')
        for tool, args in [('preview_dev_removal', {'appId': app}), ('remove_dev_deployment', removal)]:
            denied = mcp_tool(tool, args, fail=True, token=tester)
            require(denied['error']['code'] in ('forbidden', 'not_found'), 'Shared use granted dev removal')
        queued = mcp_tool('remove_dev_deployment', removal)
        require(mcp_tool('remove_dev_deployment', removal)['id'] == queued['id'], 'Removal retry created a second job')
        observed = mcp_tool('get_dev_deployment', {'id': queued['id']})
        require((observed['appId'], observed['environment'], observed['action'], observed['status'])
                == (app, 'dev', 'remove', 'queued'), 'MCP removal job did not match the reviewed target')
        context = Request(origin + '/api/v1/apps/' + app + '/development-context',
                          headers={'Authorization': 'Bearer ' + grant['accessToken']})
        with urlopen(context, timeout=15) as result:
            dev = json.load(result)
        require(dev['target']['appInstanceId'] == first['appInstanceId'] and dev['actions']['dev_session'],
                'Legacy project lost its remote development database scope')
        return {'passed': True, 'version': version}


def project_mcp_tool(binary, project, env, tool_name, arguments):
    """Exercise the project-pinned executable over the same stdio transport as a coding agent."""
    process = subprocess.Popen([str(binary), '--context', 'fixture', 'mcp'], cwd=project, env=env,
                               stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                               text=True, encoding='utf-8')
    with ThreadPoolExecutor(max_workers=1) as reader:
        def send(message):
            process.stdin.write(json.dumps({'jsonrpc': '2.0', **message}) + '\n')
            process.stdin.flush()

        def request(identifier, method, params):
            send({'id': identifier, 'method': method, 'params': params})
            response = json.loads(reader.submit(process.stdout.readline).result(timeout=15))
            require(response.get('id') == identifier and 'result' in response, 'Invalid project MCP response')
            return response['result']

        try:
            request(1, 'initialize', {'protocolVersion': '2025-03-26', 'capabilities': {},
                                      'clientInfo': {'name': 'build-fixture', 'version': '1'}})
            send({'method': 'notifications/initialized'})
            catalog = request(2, 'tools/list', {})
            require(any(tool['name'] == tool_name for tool in catalog['tools']), f'Missing {tool_name} MCP tool')
            tool = request(3, 'tools/call', {'name': tool_name, 'arguments': arguments})
            require(not tool.get('isError'), f'Project MCP {tool_name} returned an error')
            return json.loads(tool['content'][0]['text'])
        finally:
            process.stdin.close()
            process.kill()
            process.wait(timeout=5)
            process.stdout.close()


def check(cli):
    passed = []
    not_run = []

    def ok(name):
        passed.append(name)
        print('PASS ' + name, flush=True)

    with tempfile.TemporaryDirectory(prefix='miy-cli-build-') as temporary:
        root = Path(temporary).resolve()
        config = root / 'private-config'
        project = root / '한글 committed project'
        git_config = root / 'fixture.gitconfig'
        git_config.write_text('[core]\n\tautocrlf = false\n', encoding='utf-8', newline='\n')
        tools = root / 'forbidden-tools'
        tools.mkdir()
        tool_log = root / 'forbidden-tool-calls'
        for tool in ['docker', 'cargo', 'rustc', 'pnpm', 'npm', 'node', 'ssh', 'wsl']:
            if os.name == 'nt':
                (tools / (tool + '.cmd')).write_bytes(
                    ('@echo off\r\necho ' + tool + '>>"%MIY_FORBIDDEN_TOOL_LOG%"\r\nexit /b 97\r\n').encode('ascii'))
            else:
                (tools / tool).write_text('#!/bin/sh\nprintf "%s\\n" "' + tool + '" >> "$MIY_FORBIDDEN_TOOL_LOG"\nexit 97\n', encoding='utf-8', newline='\n')
                (tools / tool).chmod(0o700)
        env = {**os.environ, 'MIY_CONFIG_DIR': str(config), 'MIY_CREDENTIAL_BACKEND': 'file',
               'RUST_LOG': 'off', 'NO_PROXY': '127.0.0.1,localhost', 'no_proxy': '127.0.0.1,localhost',
               'GIT_CONFIG_NOSYSTEM': '1', 'GIT_CONFIG_GLOBAL': str(git_config),
               'PATH': str(tools) + os.pathsep + os.environ.get('PATH', ''), 'MIY_FORBIDDEN_TOOL_LOG': str(tool_log)}
        env.pop('MIY_CONTEXT', None)
        state = {'jobs': {}, 'requests': {}, 'uploads': [], 'runtime_posts': [], 'runtime_job': None,
                 'failures': [], 'lose_build_ack': True, 'hide_lookup': 1, 'lose_runtime_ack': True,
                 'next_status': 'queued', 'override': {}, 'fail_get_once': 0, 'reject_once': None}
        build_observed = threading.Event()
        login_id = str(uuid.uuid4())
        session_id = str(uuid.uuid4())
        registration_id = str(uuid.uuid4())
        release_id = str(uuid.uuid4())
        release_source = f'/api/v1/apps/{APP}/releases/{release_id}/source'
        state.update(release_archive=None, released_bytes=None, corrupt_download=False)

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *_):
                pass

            def reply(self, status, value, cookie=False):
                encoded = json.dumps(value).encode()
                try:
                    self.send_response(status)
                    self.send_header('Content-Type', 'application/json')
                    self.send_header('Content-Length', str(len(encoded)))
                    if cookie:
                        self.send_header('Set-Cookie', 'fixture=synthetic; Path=/; HttpOnly')
                    self.end_headers()
                    self.wfile.write(encoded)
                except ConnectionError:
                    pass

            def authenticated(self):
                if self.server.surface == 'console':
                    require(self.headers.get('Cookie') == 'fixture=synthetic', 'Missing console fixture session')
                else:
                    require(self.headers.get('Authorization') == 'Bearer ' + ACCESS, 'Missing fixture authentication')

            def drop(self):
                self.close_connection = True
                try:
                    self.connection.shutdown(socket.SHUT_RDWR)
                except OSError:
                    pass
                self.connection.close()

            def do_GET(self):
                try:
                    self.get()
                except Exception as error:
                    state['failures'].append(str(error))
                    self.reply(500, {'error': {'code': 'fixture_failed'}})

            def get(self):
                parsed = urlsplit(self.path)
                path, query = parsed.path, parse_qs(parsed.query)
                if path == '/api/v1/cli/install':
                    require(self.server.surface == 'portal', 'Unexpected installer origin')
                    require(not any(self.headers.get(key) for key in ('Authorization', 'Cookie', 'x-miy-csrf', 'x-miy-report-key')),
                            'Installer discovery sent private credentials')
                    self.reply(200, {'schemaVersion': 1, 'serverUrl': surfaces.portal_origin, 'downloads': []})
                    return
                if path == '/auth/options':
                    self.reply(200, {'developmentLogin': True, 'surface': self.server.surface,
                                     'portalOrigin': surfaces.portal_origin, 'consoleOrigin': surfaces.console_origin})
                    return
                require(self.server.surface == 'portal' or path == '/api/v1/me', 'Unexpected console read')
                if path != '/api/v1/capabilities':
                    self.authenticated()
                if path == '/api/v1/capabilities':
                    self.reply(200, {'schemaVersion': 1, 'cliContractVersion': 1, 'runtimePlatform': 'linux/amd64',
                                    'browserOrigins': {'dev': surfaces.portal_origin, 'prod': surfaces.portal_origin},
                                    'features': ['auth.device.v1', 'auth.sessions.v1', 'app.instances.v1', 'app.builds.v1', 'app.release-source.v1',
                                                 'lists.pagination.v1', 'app.portal-links.v1',
                                                 'runtime.preflight.v2', 'runtime.jobs.v1', 'runtime.events.v1']})
                elif path == release_source:
                    raw = state['released_bytes']
                    if raw is None:
                        self.reply(404, {'error': {'code': 'release_source_missing'}})
                        return
                    self.send_response(200)
                    self.send_header('Content-Type', 'application/x-tar')
                    self.send_header('Content-Length', str(len(raw)))
                    self.send_header('X-Miy-Archive-Sha256', hashlib.sha256(raw).hexdigest())
                    self.end_headers()
                    self.wfile.write(b'!' + raw[1:] if state['corrupt_download'] else raw)
                elif path == '/api/v1/me':
                    self.reply(200, {'id': USER, 'csrf': 'fixture-csrf', 'delegation': state.get('scope')})
                elif path in (f'/api/v1/app-instances/{INSTANCE}/development-context',
                              f'/api/v1/app-instances/{PEER_INSTANCE}/development-context',
                              f'/api/v1/app-keys/{APP_KEY}/development-context'):
                    target = PEER if str(PEER_INSTANCE) in path else TARGET
                    latest = next(reversed(state['jobs'].values()), None)
                    self.reply(200, {'target': {**target, 'environment': state.get('dev_environment', 'dev')},
                                     'actions': {'read': state.get('dev_read', True), 'build': True, 'dev_session': True, 'deploy': True},
                                     'database': None, 'installation': None, 'preview': {'status': 'available'},
                                     'latestBuild': latest if target == TARGET else None})
                elif path in (f'/api/v1/app-instances/{INSTANCE}', f'/api/v1/app-instances/{PEER_INSTANCE}'):
                    target = PEER if str(PEER_INSTANCE) in path else TARGET
                    self.reply(200, {'app': {**target, 'id': target['appId'], 'name': 'Remote build fixture',
                                             'disabled': False}, 'installations': []})
                elif path == '/api/v1/app-registrations':
                    require(query.get('appId') == [APP], 'Registration results must be scoped to the bound storage ID')
                    self.reply(200, {'registrations': [state['registration']], 'nextCursor': None})
                elif path == f'/api/v1/apps/{APP}':
                    self.reply(200, {'app': {**TARGET, 'id': APP, 'name': 'Remote build fixture'},
                                     'installations': state.get('installations', [])})
                elif path.startswith(f'/api/v1/apps/{APP}/build-requests/'):
                    request = path.rsplit('/', 1)[-1]
                    if state['hide_lookup']:
                        state['hide_lookup'] -= 1
                        self.reply(503, {'error': {'code': 'lookup_unavailable'}})
                    elif request not in state['requests']:
                        self.reply(404, {'error': {'code': 'not_found'}})
                    else:
                        self.reply(200, {**state['jobs'][state['requests'][request]], 'requestId': request, **state['override']})
                elif path.startswith('/api/v1/builds/'):
                    parts = path.split('/')
                    job = state['jobs'].get(parts[4])
                    if not job:
                        self.reply(404, {'error': {'code': 'not_found'}})
                    elif path.endswith('/logs'):
                        sequence = int(query.get('after', ['0'])[0])
                        lines = [{'sequence': 1, 'createdAt': '2026-01-01T00:00:00Z', 'text': 'Fixture build accepted.'},
                                 {'sequence': 2, 'createdAt': '2026-01-01T00:00:01Z', 'text': 'Fixture build complete.'}]
                        self.reply(200, {'id': job['id'], 'jobId': job['id'], 'logs': [line for line in lines if line['sequence'] > sequence],
                                         'nextSequence': max(sequence, 2), 'terminal': job['status'] in ['failed', 'succeeded'],
                                         'status': job['status'], 'truncated': False, 'maxBytes': 2097152})
                    elif state['fail_get_once']:
                        state['fail_get_once'] -= 1
                        self.reply(503, {'error': {'code': 'fixture_observation_unavailable'}})
                    else:
                        # The canonical GET identity can differ from a deduplicated request alias.
                        self.reply(200, {**job, 'requestId': job['canonicalRequestId'], **state['override']})
                        build_observed.set()
                elif path == '/api/v1/runtime/jobs':
                    job = state['runtime_job']
                    self.reply(200, {'jobs': [job] if job and query.get('requestId') == [job['requestId']] else [], 'nextCursor': None})
                elif state['runtime_job'] and path == '/api/v1/runtime/jobs/' + state['runtime_job']['id']:
                    self.reply(200, state['runtime_job'])
                else:
                    self.reply(404, {'error': {'code': 'not_found'}})

            def do_PUT(self):
                try:
                    self.authenticated()
                    require(self.path == release_source, 'Unexpected source restoration target')
                    raw = self.rfile.read(int(self.headers['Content-Length']))
                    if raw != state['release_archive']:
                        self.reply(409, {'error': {'code': 'release_source_digest_mismatch'}})
                        return
                    state['released_bytes'] = raw
                    self.reply(200, {'appId': APP, 'releaseId': release_id, 'sizeBytes': len(raw),
                                     'archiveSha256': hashlib.sha256(raw).hexdigest()})
                except Exception as error:
                    state['failures'].append(str(error))
                    self.reply(500, {'error': {'code': 'fixture_failed'}})

            def do_POST(self):
                try:
                    self.post()
                except Exception as error:
                    state['failures'].append(str(error))
                    self.reply(500, {'error': {'code': 'fixture_failed'}})

            def post(self):
                raw = self.rfile.read(int(self.headers.get('Content-Length', '0')))
                browser_path = self.path in ('/auth/development', f'/api/v1/cli/devices/{login_id}/decision')
                require(browser_path == (self.server.surface == 'console'), 'Unexpected fixture surface')
                if browser_path:
                    require(self.headers.get('Origin') == surfaces.console_origin, 'Missing console Origin')
                if self.path == '/api/v1/app-registrations':
                    self.authenticated()
                    registration = json.loads(raw)
                    require(registration.get('appKey') == APP_KEY and 'id' not in registration, 'Registration received an internal storage ID as the manifest key')
                    retired = state.get('retiredInstance')
                    if retired and registration.get('previousAppInstanceId') != retired:
                        code = 'stale_app_generation' if 'previousAppInstanceId' in registration else 'app_reregistration_required'
                        self.reply(409, {'error': {'code': code, 'details': {'previousAppInstanceId': retired, 'secret': SECRET}}})
                    else:
                        state['registration'] = {**TARGET, 'id': registration_id, 'status': 'approved',
                                                 'requestedBy': USER, 'devVisibility': registration.get('devVisibility', 'private')}
                        self.reply(200, state['registration'])
                    return
                if self.path == f'/api/v1/apps/{APP}/builds':
                    self.authenticated()
                    request = self.headers.get('x-miy-request-id')
                    require(str(uuid.UUID(request)) == request, 'Missing immutable build request UUID')
                    entry = json.loads((config / 'build-journal' / (request + '.json')).read_text(encoding='utf-8'))
                    require(entry['submissionStatus'] == 'sending' and entry['requestId'] == request,
                            'Build upload preceded durable journal')
                    require(entry['archiveHash'] == hashlib.sha256(raw).hexdigest() == self.headers.get('x-miy-archive-sha256')
                            and entry['sizeBytes'] == len(raw), 'Source digest/size differs from durable journal')
                    require(entry['sourceCommit'] == self.headers.get('x-miy-source-commit') and entry['platform'] == self.headers.get('x-miy-platform'),
                            'Committed source/platform differs from journal')
                    require(entry['origin'] == origin and entry['userId'] == USER and entry['context'] == 'fixture', 'Journal identity is unbound')
                    with tarfile.open(fileobj=io.BytesIO(raw)) as archive:
                        names = archive.getnames()
                        require(archive.extractfile('README.md').read() == b'Fixture endpoint documentation.\n', 'Root README omitted or changed')
                        require(all(member.isfile() for member in archive.getmembers()), 'Source contains a link/special file')
                        require('src/main.rs' in names and 'manifest.json' in names, 'Source snapshot is incomplete')
                        require(not any(name.startswith(('.git/', '.miy/', '.miy-tools/', 'dist/', 'target/')) or name in ['.env', '.mcp.json', 'src/.env'] for name in names),
                                'Private/generated files entered source archive')
                        require(SECRET.encode() not in raw, 'Known credential fixture was uploaded')
                    state['uploads'].append((request, hashlib.sha256(raw).hexdigest()))
                    if state['release_archive'] is None:
                        state['release_archive'] = raw
                    if state['reject_once']:
                        code = state['reject_once']
                        state['reject_once'] = None
                        self.reply(409, {'error': {'code': code}})
                        return
                    if request in state['requests']:
                        job = state['jobs'][state['requests'][request]]
                        job['status'] = 'queued'
                    else:
                        job_id = str(uuid.uuid4())
                        job = {'id': job_id, 'requestId': request, 'canonicalRequestId': request,
                               'actor': USER, 'userId': USER, 'appId': APP, 'environment': 'dev', 'action': 'build',
                               'status': state['next_status'], 'step': 'queued', 'errorCode': None, 'imageId': None,
                               'sourceCommit': entry['sourceCommit'], 'archiveHash': entry['archiveHash'], 'sizeBytes': entry['sizeBytes'],
                               'platform': entry['platform'], 'version': entry['version'], 'bundleVersion': entry['bundleVersion'], 'retryable': False}
                        state['jobs'][job_id] = job
                        state['requests'][request] = job_id
                    if state['lose_build_ack']:
                        state['lose_build_ack'] = False
                        self.drop()
                    else:
                        self.reply(200, job)
                    return
                body = json.loads(raw or b'{}')
                if self.path == '/auth/cli/device':
                    self.reply(200, {'id': login_id, 'deviceCode': DEVICE, 'userCode': 'ABCDE-FGHJK',
                                     'verificationPath': f'/cli/device/{login_id}', 'expiresIn': 300, 'interval': 1})
                elif self.path == '/auth/development':
                    self.reply(200, {}, cookie=True)
                elif self.path == f'/api/v1/cli/devices/{login_id}/decision':
                    self.authenticated()
                    self.reply(200, {'approved': True})
                elif self.path == '/auth/cli/token':
                    self.reply(200, {'status': 'approved', 'sessionId': session_id, 'userId': USER, 'accessToken': ACCESS,
                                     'refreshToken': REFRESH, 'tokenType': 'Bearer', 'expiresIn': 900,
                                     'refreshExpiresAt': (datetime.now(timezone.utc) + timedelta(days=30)).isoformat()})
                elif self.path == f'/api/v1/apps/{APP}/runtime/preflight':
                    self.authenticated()
                    self.reply(200, {'input': body, 'expectedState': {'target': body['target'], 'installation': None},
                                     'checks': [], 'changes': [], 'canSubmit': True, 'fullyChecked': True,
                                     'desiredState': 'running', 'requiresConfirmation': False, 'preservesDatabase': True})
                elif self.path == f'/api/v1/apps/{APP}/runtime':
                    self.authenticated()
                    entry = json.loads((config / 'journal' / (body['idempotencyKey'] + '.json')).read_text(encoding='utf-8'))
                    require(entry['payload'] == body and entry['submissionStatus'] == 'sending', 'Deployment preceded durable payload')
                    require('upload' not in entry and entry['serverBuild']['imageId'] == IMAGE, 'Deployment journal does not name its server build')
                    require(body['imageId'] == IMAGE and body['action'] == 'deploy', 'Deployment did not use server image directly')
                    state['runtime_posts'].append(body)
                    if state['lose_runtime_ack']:
                        state['lose_runtime_ack'] = False
                        self.drop()
                    else:
                        state['runtime_job'] = {'id': str(uuid.uuid4()), 'requestId': body['idempotencyKey'], 'appId': APP,
                                                'environment': 'dev', 'action': 'deploy', 'imageId': IMAGE, 'status': 'succeeded'}
                        self.reply(200, state['runtime_job'])
                else:
                    raise AssertionError('Unexpected mutating request: ' + self.path)

        def call(args, expected=0, cwd=None, output='json'):
            result = subprocess.run([str(cli), '--output', output, '--no-input', *args], cwd=cwd or project,
                                    env=env, stdin=subprocess.DEVNULL, capture_output=True, timeout=COMMAND_TIMEOUT)
            require(not state['failures'], '; '.join(state['failures']))
            require(all(secret.encode() not in result.stdout + result.stderr for secret in [ACCESS, REFRESH, DEVICE, SECRET]), 'Credential fixture leaked to output')
            if output == 'jsonl':
                require(result.returncode == expected, 'JSONL observation failed')
                return [json.loads(line) for line in result.stdout.splitlines()]
            value = json.loads(result.stdout)
            require(result.returncode == expected and value['ok'] == (expected == 0),
                    f'CLI result mismatch for {args}: expected {expected}, got {result.returncode}, code={value.get("error", {}).get("code") if value.get("error") else None}')
            return value

        def git(*args):
            return subprocess.run(['git', '-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid',
                                   '-c', 'commit.gpgsign=false', *args], cwd=project, env=env,
                                  capture_output=True, check=True, timeout=30).stdout.decode().strip()

        def change_source(label):
            with (project / 'src/main.rs').open('a', encoding='utf-8', newline='\n') as file:
                file.write('\n// ' + label + '\n')
            git('add', 'src/main.rs')
            git('commit', '--quiet', '-m', label)

        with output_contract.surface_servers(Handler, SimpleNamespace()) as (surfaces, origin):
            call(['context', 'add', 'fixture', '--url', origin], cwd=root)
            call(['--context', 'fixture', 'auth', 'login', '--account', 'developer'], cwd=root)
            started = call(['--context', 'fixture', 'app', 'init', str(project), '--id', APP_KEY, '--name', 'Remote build fixture'], cwd=root)['data']
            steps = started['next']
            require('miy auth login' not in steps and 'miy auth status' in steps,
                    'App initialization restarts login even with an active session')
            require(steps.index('miy auth status') < steps.index('miy component sync') < steps.index('miy app check --harness-only'),
                    'Project setup must check the selected identity before fetching defaults and checking the harness')
            require(any('--dev-visibility private' in step and '--dev-visibility shared' in step for step in steps),
                    'Initialization omitted the explicit choice of authorized dev users')
            require(started['appInstanceId'] is None and not (project / '.miy/app-instance.json').exists(),
                    'Offline starter was silently bound')
            starter = root / '새 앱 starter'
            def init_bound(key=APP_KEY, expected=0):
                return call(['--context', 'fixture', '--app-instance', str(PEER_INSTANCE), 'app', 'init', str(starter),
                             '--id', key, '--name', 'Shared starter'], expected=expected, cwd=root)
            require(init_bound('different-key', expected=6)['error']['code'] == 'app_instance_mismatch'
                    and not starter.exists(), 'Init ignored the key of the selected app instance')
            for flag, value in [('dev_environment', 'prod'), ('dev_read', False)]:
                state[flag] = value
                try:
                    require(init_bound(expected=6)['error']['code'] == 'app_instance_mismatch' and not starter.exists(),
                            'Non-dev or non-readable target created a starter')
                finally:
                    del state[flag]
            starter.mkdir()
            bound = init_bound()['data']
            require(bound['appKey'] == APP_KEY and bound['appInstanceId'] == str(PEER_INSTANCE) and not any('app register' in step for step in bound['next']),
                    'A bound starter suggests another registration')
            peer_context = call(['--project', str(starter), 'app', 'dev-context'], cwd=root)['data']['target']
            require(peer_context['appId'] == PEER['appId'] and peer_context['appInstanceId'] == str(PEER_INSTANCE),
                    'A same-key starter lost its explicit dev instance')
            require(init_bound(expected=6)['error']['code'] == 'destination_must_be_empty',
                    'Bound starter overwrote an existing checkout')
            ok('explicit app init binds a verified dev instance before any registration and rejects conflicting selectors')
            info = call(['describe', '--command', 'app register'])['data']['command']
            option = next(arg for arg in info['arguments'] if arg['long'] == 'dev-visibility')
            require(set(option['schema']['enum']) == {'private', 'shared'}, 'CLI help lacks the first-registration choices')
            registered = call(['--context', 'fixture', 'app', 'register', '--dev-visibility', 'shared'])['data']
            require(registered['devVisibility'] == 'shared', 'CLI did not send the explicit shared audience')
            repeated = call(['--context', 'fixture', 'app', 'register'])['data']
            require(repeated == registered, 'Registration retry lost the original registration receipt')
            conflict = call(['--context', 'fixture', 'app', 'register', '--dev-visibility', 'private'], expected=6)
            require(conflict['error']['code'] == 'app_dev_visibility_conflict', 'Retry silently changed the dev audience')
            require(registered['appInstanceId'] == str(INSTANCE), 'Registered the wrong instance')
            binding = call(['--context', 'fixture', '--app-instance', str(INSTANCE), 'app', 'bind'])['data']
            require(binding['appId'] == APP and binding['appKey'] == APP_KEY, 'Binding conflated app key and storage ID')
            context = call(['--context', 'fixture', 'app', 'dev-context'])['data']
            require(context['target']['appInstanceId'] == str(INSTANCE) and context['actions']['dev_session']
                    and context['localBuild']['status'] == 'missing', 'Development state differs from the bound project')
            tool_context = project_mcp_tool(project / PROJECT_CLI, project, env, 'get_development_context', {})
            require(tool_context == context, 'CLI and project MCP displayed different targets or actions')
            call(['--context', 'fixture', '--app-instance', str(PEER_INSTANCE), 'app', 'bind'], expected=6)
            state['scope'] = {**TARGET, 'actions': ['read'], 'environment': 'dev', 'expiresAt': '2030-01-01T00:00:00Z',
                              'privateCredential': SECRET}
            status = call(['--context', 'fixture', 'auth', 'status'])['data']
            require(status['delegation']['actions'] == ['read'] and status['delegation']['appInstanceId'] == str(INSTANCE),
                    'CLI status lost effective delegation actions or instance')
            del state['scope']
            ok('registration, immutable project binding, CLI and project MCP dev context, scoped auth status')
            retired_checkout = root / 'reused-key'
            retired_checkout.mkdir()
            shutil.copy(project / 'manifest.json', retired_checkout / 'manifest.json')
            retired = str(uuid.uuid4())
            state['retiredInstance'] = retired
            rejection = call(['--context', 'fixture', 'app', 'register'], cwd=retired_checkout, expected=6)['error']
            require(rejection['details']['previousAppInstanceId'] == retired
                    and rejection['recovery']['args'] == ['app', 'register', '--previous-app-instance-id', retired],
                    'Retired instance confirmation was lost')
            call(['--context', 'fixture', 'app', 'register', '--previous-app-instance-id', str(uuid.uuid4())],
                 cwd=retired_checkout, expected=6)
            require(not (retired_checkout / '.miy/app-instance.json').exists(), 'Stale registration wrote a binding')
            call(['--context', 'fixture', *rejection['recovery']['args']], cwd=retired_checkout)
            del state['retiredInstance']
            ok('reusing a removed key requires explicit latest-generation acknowledgement')
            component_fixture(project)
            (project / 'README.md').write_text('Fixture endpoint documentation.\n', encoding='utf-8', newline='\n')
            (project / '.env').write_text(SECRET, encoding='utf-8', newline='\n')
            (project / 'src/.env').write_text(SECRET, encoding='utf-8', newline='\n')
            git('-c', 'init.templateDir=', 'init', '--quiet')
            git('add', '.')
            git('commit', '--quiet', '-m', 'Committed synthetic app')
            installation = {**TARGET, 'id': str(uuid.uuid4()), 'name': 'Remote build fixture',
                            'manifestName': 'Fixture', 'version': '0.1.0', 'environment': 'dev', 'releaseId': release_id,
                            'kind': 'docker_app', 'dbStatus': 'ready', 'runtimeStatus': 'running', 'desiredState': 'running',
                            'generation': 1, 'health': {'status': 'healthy', 'consecutiveFailures': 0},
                            'canManage': True, 'canPromote': False}
            state['installations'] = [installation]
            for commit, present in [(git('rev-parse', 'HEAD'), True), ('a' * 40, False)]:
                installation['sourceCommit'] = commit
                running = call(['--context', 'fixture', 'app', 'status'])['data']['installations'][0]
                accepting = call(['--context', 'fixture', 'app', 'accept', '--dry-run'])['data']['target']
                require(all(item['releaseId'] == release_id and item['sourceInLocalHistory'] is present
                            for item in (running, accepting)), 'Status and acceptance disagree with checkout history')
            state['installations'] = [{**installation, **PEER}]
            for view in (['status'], ['accept', '--dry-run']):
                error = call(['--context', 'fixture', 'app', *view], expected=8)['error']
                require(error['code'] == 'invalid_app_identity', 'An installation of a same-key peer was trusted')
            del state['installations']
            ok('status and acceptance share instance-bound Git history and reject a same-key peer installation')

            dirty = project / 'src/uncommitted.rs'
            dirty.write_text('// uncommitted source must not reach server', encoding='utf-8', newline='\n')
            invalid = call(['--context', 'fixture', 'app', 'build', '--no-wait'], expected=6)
            require(invalid['error']['code'] == 'commit_source_before_building' and not state['uploads'], 'Dirty source was submitted')
            dirty.unlink()
            ok('dirty source is rejected before upload without local tool execution')

            journal = config / 'build-journal'
            mismatch = call(['--context', 'fixture', '--app', 'other-app', 'app', 'build', '--no-wait'], expected=6)
            require(mismatch['error']['code'] == 'app_instance_mismatch' and not list(journal.glob('*.tar')),
                    'An unpublished local archive survived a target error')

            result = call(['--context', 'fixture', 'app', 'build', '--no-wait'], expected=8)
            require(result['error']['code'] == 'build_submission_unknown', 'Lost acknowledgement lost recovery semantics')
            request = result['error']['details']['requestId']
            require(len(state['uploads']) == 1 and (config / 'build-journal' / (request + '.tar')).is_file(), 'Lost acknowledgement duplicated upload or discarded source')
            ok('committed filtered source, durable actor-bound journal and lost upload acknowledgement')

            resumed = call(['--context', 'fixture', 'job', 'resume', request, '--no-wait'])['data']
            build_id = resumed['id']
            require(not (journal / (request + '.tar')).exists(), 'Queued source still occupies the client journal')
            call(['--context', 'fixture', 'job', 'get', build_id])
            call(['--context', 'fixture', 'app', 'build', '--no-wait'])
            require(len(state['uploads']) == 1, 'Resume/repeated build duplicated accepted source transfer')
            state['override'] = {'archiveHash': 'f' * 64}
            call(['--context', 'fixture', 'job', 'resume', request, '--no-wait'], expected=8)
            state['override'] = {}
            ok('accepted build recovery and receipt mismatch rejection without another upload')

            job = state['jobs'][build_id]
            job.update(status='succeeded', imageId=IMAGE, step='completed')
            job['canonicalRequestId'] = str(uuid.uuid4())
            receipt_file = project / 'dist/image.json'
            receipt_file.parent.mkdir(exist_ok=True)
            receipt_file.mkdir()
            blocked = call(['--context', 'fixture', 'job', 'resume', request], expected=7)
            require(blocked['error']['code'] == 'build_metadata_unavailable'
                    and blocked['error']['recovery']['args'][-3:] == [request, '--environment', 'dev'],
                    'Receipt write failure did not preserve its original recovery command')
            receipt_file.rmdir()
            result = call(['--context', 'fixture', 'job', 'resume', build_id])['data']
            require(result['metadataWritten'] and json.loads((project / 'dist/image.json').read_text(encoding='utf-8'))['serverBuild']['jobId'] == build_id,
                    'Completed server build did not publish local deployment receipt')
            # Recover a remote job into its exact checkout after losing all local provenance files.
            receipt_file.unlink()
            (project / 'dist/build.json').unlink()
            for file in journal.iterdir():
                if file.is_file():
                    file.unlink()
            missing = call(['--context', 'fixture', 'app', 'dev-context'])['data']['localBuild']
            require(missing['status'] == 'missing' and missing['recovery'] == {
                'executable': 'miy',
                'args': ['--app-instance', str(INSTANCE), 'job', 'resume', build_id, '--environment', 'dev'],
            }, 'Missing instance-bound dev build recovery')
            restored = call(['--context', 'fixture', *missing['recovery']['args']])['data']
            require(restored['metadataWritten'] and restored['serverBuild']['appInstanceId'] == str(INSTANCE)
                    and restored['serverBuild']['appId'] == APP and restored['serverBuild']['appKey'] == APP_KEY,
                    'Remote receipt recovery lost its app identity')
            require(json.loads((project / 'dist/build.json').read_text())['appId'] == APP_KEY and len(state['uploads']) == 1,
                    'Receipt recovery changed the portable build metadata or submitted another build')
            verified = call(['--context', 'fixture', 'app', 'dev-context'])['data']['localBuild']
            require(verified['status'] == 'matchesCheckout' and verified['serverVerification'] == 'verified',
                    'Local metadata was presented without checking the issuing server job')
            ok('receipt recovery without local journal rechecks the authorized job and exact source archive')

            shared = root / 'different-owner-same-key'
            subprocess.run(['git', 'clone', '--quiet', str(project), str(shared)], check=True, env=env)
            call(['--context', 'fixture', '--app-instance', str(PEER_INSTANCE), 'app', 'bind'], cwd=shared)
            shutil.copytree(project / 'dist', shared / 'dist')
            call(['--context', 'fixture', 'app', 'deploy', '--dry-run'], cwd=shared, expected=6)
            require(not state['runtime_posts'] and len(state['uploads']) == 1, 'Another instance reused the receipt')
            ok('two owners can bind the same manifest key while deploy rejects the other instance receipt')
            logs = call(['--context', 'fixture', 'job', 'logs', build_id])['data']
            require(len(logs['logs']) == 2 and logs['nextSequence'] == 2, 'Build logs lost their sequence')
            lines = call(['--context', 'fixture', 'job', 'watch', build_id, '--after', '0'], output='jsonl')
            require(len(lines) == 3 and lines[-1]['data']['status'] == 'succeeded', 'JSONL build observation omitted logs or terminal result')
            invalid_cursor = call(['--context', 'fixture', 'job', 'watch', build_id, '--after', 'invalid'], expected=2)
            require(invalid_cursor['error']['code'] == 'invalid_build_log_cursor', 'Invalid log cursor lost its typed usage error')
            ok('canonical build identity, completed receipts, bounded logs and JSONL observation')

            source_args = ['--context', 'fixture', '--app-instance', str(INSTANCE), 'app', 'source']
            destination = root / '복구 소스.tar'
            download = source_args + ['download', '--release', release_id, '--out', str(destination)]
            recovered = root / '복원한 새 작업본'
            checkout = source_args + ['checkout', '--release', release_id, '--out', str(recovered)]
            absent = call(checkout, cwd=root, expected=5)
            require(absent['error']['code'] == 'release_source_missing' and not recovered.exists(),
                    'Missing release source published a checkout')
            absent = call(download, expected=5)
            require(absent['error']['code'] == 'release_source_missing' and not destination.exists(),
                    'Missing release source created local output or lost the recovery code')
            restored = call(['--project', str(project)] + source_args + ['upload', '--release', release_id], cwd=root)['data']
            require(restored['archiveSha256'] == job['archiveHash'], 'Project restore differed from original build bytes')
            state['corrupt_download'] = True
            call(download, expected=8)
            call(checkout, cwd=root, expected=8)
            require(not recovered.exists() and not list(root.glob('.miy-checkout-*')),
                    'Corrupt source left a public or partial checkout')
            require(not destination.exists(), 'Corrupt download published unverified bytes')
            state['corrupt_download'] = False
            downloaded = call(download)['data']
            require(downloaded['archiveSha256'] == job['archiveHash'] and destination.read_bytes() == state['release_archive'],
                    'Release download changed the original build bytes')
            call(download, expected=6)
            call(source_args + ['upload', '--release', release_id, '--archive', str(destination)])
            ok('release source restores from project or tar and downloads atomically with digest and overwrite checks')

            recovered_source = call(checkout, cwd=root)['data']
            fingerprint = recovered_source['setup']['mcpConfiguration']['projectFingerprint']
            require(recovered_source['archiveSha256'] == job['archiveHash']
                    and recovered_source['appInstanceId'] == str(INSTANCE)
                    and recovered_source['releaseId'] == release_id and not recovered_source['upgradeRequired']
                    and fingerprint != context['projectFingerprint'], 'Checkout lost its release or directory identity')
            require(not any((recovered / file).exists() for file in ('.git', '.env', 'src/.env', 'dist', 'target'))
                    and all((recovered / file).is_file() for file in ('.gitignore', '.dockerignore',
                            '.miy/context.json', '.miy/app-instance.json', '.pi/mcp.json', '.mcp.json',
                            '.codex/config.toml', PROJECT_CLI)), 'Checkout retained private data or missed project setup')
            require((project / 'src/main.rs').read_bytes() == (recovered / 'src/main.rs').read_bytes(),
                    'Checkout edited application code')
            restored_mcp = project_mcp_tool(recovered / PROJECT_CLI, recovered, env, 'get_development_context',
                                            {'expectedProjectFingerprint': fingerprint})
            require(restored_mcp['target'] == context['target'] and restored_mcp['projectFingerprint'] == fingerprint,
                    'Restored MCP resolved another instance or checkout')
            conflict = call(checkout, cwd=root, expected=6)
            require(conflict['error']['code'] == 'release_source_output_exists'
                    and not list(root.glob('.miy-checkout-*')), 'Checkout overwrote an existing directory')
            ok('new verified checkout binds the release and project MCP without carrying history or local state')

            call(['--context', 'fixture', 'app', 'deploy', '--dry-run'])
            require(not state['runtime_posts'], 'Dry-run submitted deployment')
            result = call(['--context', 'fixture', 'app', 'deploy', '--no-wait'], expected=8)
            runtime_request = result['error']['details']['requestId']
            call(['--context', 'fixture', '--app-instance', str(INSTANCE), 'job', 'resume', runtime_request, '--environment', 'dev', '--no-wait'])
            require(len(state['runtime_posts']) == 2 and state['runtime_posts'][0] == state['runtime_posts'][1], 'Deployment recovery changed original request')
            require(not tool_log.exists(), 'Remote build or deployment invoked local Docker/language tools/SSH')
            ok('direct server-image deployment and unknown-result recovery without Docker export')

            image_file = project / 'dist/image.json'
            original = image_file.read_bytes()
            image = json.loads(original)
            image['serverBuild']['origin'] = 'https://wrong.example'
            image_file.write_text(json.dumps(image), encoding='utf-8', newline='\n')
            before = len(state['runtime_posts'])
            call(['--context', 'fixture', 'app', 'deploy', '--no-wait'], expected=6)
            image_file.write_bytes(original)
            require(len(state['runtime_posts']) == before, 'Foreign receipt caused deployment')
            ok('cross-origin receipt refuses deployment before mutation')

            image['serverBuild'] = {'jobId': False}
            image_file.write_text(json.dumps(image), encoding='utf-8', newline='\n')
            malformed = call(['--context', 'fixture', 'app', 'deploy', '--no-wait'], expected=7)
            image_file.write_bytes(original)
            require(malformed['error']['code'] == 'invalid_server_build_receipt' and len(state['runtime_posts']) == before,
                    'Malformed receipt lost its typed error or submitted a runtime request')
            ok('malformed build receipt preserves typed validation error without deployment')

            change_source('queue refusal fixture')
            state['reject_once'] = 'build_queue_full'
            count = len(state['uploads'])
            build_args = ['--context', 'fixture', 'app', 'build', '--no-wait']
            rejected = call(build_args, expected=6)['error']
            rejected_id = rejected['details']['requestId']
            require(rejected['code'] == 'build_queue_full' and rejected['recovery']['args'][-2:] == ['app', 'build']
                    and rejected_id not in state['requests'] and not (journal / (rejected_id + '.tar')).exists(),
                    'Confirmed pre-admission rejection lost its fresh-build guidance or retained the source')
            prior = call(['--context', 'fixture', 'job', 'resume', rejected_id, '--no-wait'], expected=6)
            require(prior['error']['code'] == 'build_submission_rejected' and len(state['uploads']) == count + 1,
                    'Resuming an explicitly rejected build submitted another request')
            with ThreadPoolExecutor(max_workers=2) as pool:
                results = list(pool.map(call, [build_args, build_args]))
            require(results[0]['data']['id'] == results[1]['data']['id'] and len(state['uploads']) == count + 2
                    and state['uploads'][-1][0] != rejected_id and state['uploads'][-1][1] == state['uploads'][-2][1]
                    and not list(journal.glob('*.tar')), 'Concurrent explicit retries did not share one fresh request')
            ok('a full queue releases local source; same-commit concurrent builds submit one fresh request after rejection')

            change_source('timeout fixture')
            result = call(['--context', 'fixture', 'app', 'build', '--timeout', '1'], expected=8)
            request = result['error']['details']['requestId']
            pending = call(['--context', 'fixture', 'job', 'resume', request, '--no-wait'])['data']
            require(pending['status'] == 'queued', 'Timeout cancelled accepted build')
            count = len(state['uploads'])
            state['jobs'][pending['id']].update(step='waiting_for_storage')
            waiting = call(['--context', 'fixture', 'job', 'resume', request, '--no-wait'])['data']
            require(waiting['id'] == pending['id'] and waiting['step'] == 'waiting_for_storage'
                    and len(state['uploads']) == count, 'Storage wait resubmitted the source')
            state['jobs'][pending['id']].update(status='failed', step='failed', errorCode='docker_storage_low')
            failure = call(['--context', 'fixture', 'job', 'resume', request, '--no-wait'], expected=9)['error']
            require(failure['code'] == 'docker_storage_low' and failure['details']['jobId'] == pending['id']
                    and failure['recovery']['args'] == ['--context', 'fixture', 'job', 'logs', pending['id']],
                    'Terminal storage failure did not identify the server build logs')
            require(len(state['uploads']) == count, 'Resuming terminal failure started another build')
            call(['--context', 'fixture', 'app', 'build', '--no-wait'])
            require(len(state['uploads']) == count + 1 and state['uploads'][-1][0] != request, 'Explicit new build reused failed request')
            ok('timeout and storage wait preserve one upload; exhausted storage points to server logs; explicit build starts a new attempt')

            change_source('receiving fixture')
            state['next_status'] = 'receiving'
            received = call(['--context', 'fixture', 'app', 'build', '--no-wait'])['data']
            receiving_source = journal / (received['requestId'] + '.tar')
            require(receiving_source.is_file(), 'An unfinished receiver lost the required source')
            state['reject_once'] = 'build_queue_full'
            call(['--context', 'fixture', 'job', 'resume', received['requestId'], '--no-wait'], expected=6)
            require(receiving_source.is_file() and state['uploads'][-1] == state['uploads'][-2],
                    'A post-admission refusal discarded a receiving request')
            call(['--context', 'fixture', 'job', 'resume', received['requestId'], '--no-wait'])
            require(state['uploads'][-1] == state['uploads'][-2] and not receiving_source.exists(),
                    'Receiving recovery changed request identity or retained an acknowledged source transfer')
            ok('interrupted receiving state resumes the same whole source archive and request')

            change_source('network observation fixture')
            state['next_status'] = 'queued'
            state['fail_get_once'] = 1
            result = call(['--context', 'fixture', 'app', 'build'], expected=8)
            require(result['error']['details']['requestId'] and result['error']['recovery']['args'], 'Network failure lost build recovery identity')
            count = len(state['uploads'])
            call(['--context', 'fixture', 'job', 'resume', result['error']['details']['requestId'], '--no-wait'])
            require(len(state['uploads']) == count, 'Network observation recovery duplicated build')
            ok('network loss during observation retains original request and usable recovery command')

            if os.name != 'nt':
                change_source('interrupt fixture')
                state['next_status'] = 'queued'
                count = len(state['uploads'])
                build_observed.clear()
                process = subprocess.Popen([str(cli), '--output', 'json', '--no-input', '--context', 'fixture', 'app', 'build'],
                                           cwd=project, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
                try:
                    require(build_observed.wait(timeout=COMMAND_TIMEOUT) and len(state['uploads']) == count + 1,
                            'Interrupt fixture never observed the submitted build')
                    process.send_signal(signal.SIGINT)
                    stdout, _ = process.communicate(timeout=10)
                    value = json.loads(stdout)
                    require(process.returncode == 130 and value['error']['details']['remoteWorkCancelled'] is False, 'Interrupt cancelled or lost accepted build')
                    call(['--context', 'fixture', 'job', 'resume', value['error']['details']['requestId'], '--no-wait'])
                    require(len(state['uploads']) == count + 1, 'Interrupt recovery duplicated accepted build')
                finally:
                    if process.poll() is None:
                        process.kill()
                        process.communicate()
                ok('Ctrl-C stops observation and resumes the accepted request without cancellation or duplication')
            else:
                not_run.append('Ctrl-C during observation requires a Windows console control event')
            require(not state['failures'] and not tool_log.exists(), 'Fixture failed or invoked a forbidden local build tool')
    return {'passed': len(passed), 'cases': passed, 'notRun': not_run, 'realWorkerBuild': False}


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--cli', type=Path, required=True)
    parser.add_argument('--legacy-core', type=Path, help='Private disposable fixture issued by check-server-builds.py')
    args = parser.parse_args()
    result = check_legacy_core(args.cli.resolve(), args.legacy_core) if args.legacy_core else check(args.cli.resolve())
    print(json.dumps(result, indent=2))
