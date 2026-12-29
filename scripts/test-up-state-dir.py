#!/usr/bin/env python3
"""Run up.sh with owned temporary state and mocked build/service commands.

Inline Python still normalizes/reads paths. Docker, Cargo, pnpm, bootstrap and
service commands are replaced by Bash functions, even if up.sh prepends Cargo's
real directory to PATH. No daemon, network, real build or operating state is used.
"""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


ROOT = Path(__file__).resolve().parent.parent
STUB = r'''
import json, os, sys
from pathlib import Path
name, args = sys.argv[1], sys.argv[2:]
root = Path(os.environ['MIY_UP_TEST_ROOT'])
state = os.environ.get('MIY_STATE_DIR')
with Path(os.environ['MIY_UP_TEST_LOG']).open('a') as log:
    log.write(json.dumps({'name': name, 'args': args, 'state': state, 'cwd': str(Path.cwd())}) + '\n')

if name == 'python3':
    if args[0] in ('-c', '-'):
        # Execute up.sh's real path normalization and settings reader only.
        if args[0] == '-c' and os.environ.get('MIY_UP_TEST_FAIL_NORMALIZATION'):
            sys.exit(23)
        os.execv(sys.executable, [sys.executable, *args])
    if args[0] == 'scripts/bootstrap.py':
        selected = state
        for index, arg in enumerate(args[1:], 1):
            if arg == '--state-dir': selected = args[index + 1]
            elif arg.startswith('--state-dir='): selected = arg.split('=', 1)[1]
        target = Path(selected or root / '.local').resolve()
        assert target.is_relative_to(root), 'fixture cannot write outside its temporary checkout'
        target.mkdir(parents=True, exist_ok=True)
        settings = {'origin': 'https://portal.invalid', 'consoleOrigin': 'https://console.invalid',
            'devPortalOrigin': 'https://dev.invalid', 'identityAdminUrl': 'http://127.0.0.1:18181/identity',
            'proxyMode': 'external', 'developmentLogin': False}
        if '--web-root' in args:
            settings['webRoot'] = args[args.index('--web-root') + 1]
        if '--profile' not in args:
            settings['proxyMode'] = 'local'
            if os.environ.get('MIY_UP_TEST_CA'):
                settings['caFile'] = str(target / 'test CA.pem')
        (target / 'server.json').write_text(json.dumps(settings))
        (target / 'compose.env').write_text('# fixture only\n')
        # Model bootstrap's absolute MIY_FRAME_RUNTIME_DIR contract independently
        # of the path that up.sh later passes to pnpm.
        (root / 'core-frame-path.txt').write_text(str(target / 'frame-runtime'))
    elif args in (['scripts/configure-identity.py'], ['scripts/services.py', 'start']):
        pass
    else:
        raise AssertionError('unexpected Python script')
elif name == 'pnpm':
    if args in (['install', '--frozen-lockfile'], ['build'], ['--filter', '@miy/fixtures', 'build']):
        pass
    elif args[:2] == ['--filter', '@miy/platform']:
        out = Path(args[args.index('--outDir') + 1])
        assert out.is_relative_to(root) and out.is_dir()
        assert '--no-emptyOutDir' in args
        (out / 'index.html').write_text('fixture platform')
    else:
        assert args[:5] == ['--filter', '@miy/frame-runtime', 'exec', 'vite', 'build']
        out = Path(args[args.index('--outDir') + 1])
        # pnpm --filter ... exec runs from the package, not the repository root.
        package = root / 'web/frame-runtime'
        destination = (package / out).resolve()
        assert destination.is_relative_to(root), 'frame build escaped its fixture'
        destination.mkdir(parents=True, exist_ok=True)
        (destination / 'index.html').write_text('fixture frame runtime\n')
elif name == 'docker':
    if args[0] == 'compose':
        assert args[1] == '--env-file' and Path(args[2]).is_file()
        assert args[3:] in (['up', '-d', 'postgres', 'keycloak'], ['up', '-d'])
        web = json.loads((Path(state) / 'server.json').read_text()).get('webRoot', root / 'web/platform/dist')
        assert Path(web).is_dir() and os.environ['MIY_PLATFORM_WEB_DIR'] == str(web)
    elif args[0] == 'build':
        assert args[1:3] == ['-f', 'ops/browser.Dockerfile']
    elif args == ['inspect', 'miy-v2-validation-browser']:
        sys.exit(1)
    else:
        assert args[:4] == ['run', '-d', '--name', 'miy-v2-validation-browser']
elif name == 'cargo':
    assert args == ['build', '--locked']
elif name == 'bash':
    assert args in (['scripts/run-service.sh', 'migrate'], ['scripts/run-service.sh', 'seed'],
                    ['scripts/run-service.sh', 'catalog-sync', '--file',
                     os.environ.get('MIY_OFFICIAL_APP_CATALOG', 'registry/apps/catalog.json')])
elif name == 'curl':
    assert args[-1].endswith(('/.well-known/openid-configuration', '/api/health', '/json/version'))
else:
    raise AssertionError('unexpected external command')
'''


class UpStateDirectoryTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix='miy-up-state-test-')
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name).resolve()
        (self.root / 'scripts').mkdir()
        shutil.copyfile(ROOT / 'scripts/up.sh', self.root / 'scripts/up.sh')
        self.stub = self.root / 'stub.py'
        self.stub.write_text(STUB)
        self.log = self.root / 'commands.jsonl'
        self.startup = self.root / 'stub-functions.sh'
        self.startup.write_text(
            'miy_up_stub() { command "$MIY_UP_TEST_PYTHON" "$MIY_UP_TEST_STUB" "$@"; }\n'
            + ''.join(f'{name}() {{ miy_up_stub {name} "$@"; }}\n'
                      for name in ('python3', 'pnpm', 'docker', 'cargo', 'bash', 'curl'))
        )
        self.env = {key: value for key, value in os.environ.items() if not key.startswith('MIY_')}
        self.env.update({'BASH_ENV': str(self.startup), 'MIY_UP_TEST_PYTHON': sys.executable,
                         'MIY_UP_TEST_STUB': str(self.stub), 'MIY_UP_TEST_LOG': str(self.log),
                         'MIY_UP_TEST_ROOT': str(self.root)})

    def run_setup(self, args, expected, env_state=None):
        if env_state is not None:
            self.env['MIY_STATE_DIR'] = env_state
        # Start outside the checkout too: up.sh is responsible for selecting it.
        result = subprocess.run(['bash', str(self.root / 'scripts/up.sh'),
                                 '--profile', 'server', '--origin', 'https://portal.invalid', *args],
                                cwd=self.root.parent, env=self.env, capture_output=True, text=True,
                                timeout=15)
        self.assertEqual(result.returncode, 0, result.stderr)
        expected = (self.root / expected).resolve()
        core_frame = Path((self.root / 'core-frame-path.txt').read_text())
        self.assertEqual(core_frame, expected / 'frame-runtime')
        self.assertTrue((core_frame / 'index.html').is_file(), 'Core cannot find the built frame runtime')
        events = [json.loads(line) for line in self.log.read_text().splitlines()]
        build = next(event for event in events if event['name'] == 'pnpm' and '@miy/frame-runtime' in event['args'])
        self.assertEqual(build['args'][build['args'].index('--outDir') + 1], str(core_frame))
        for event in events:
            # The normalization command itself runs before the final export.
            if event['name'] == 'python3' and event['args'][0] == '-c':
                continue
            self.assertEqual(event['state'], str(expected), event)
        self.assertIn('Platform ready: https://portal.invalid', result.stdout)
        self.assertEqual([event['args'] for event in events if event['name'] == 'bash'],
                         [['scripts/run-service.sh', 'migrate'], ['scripts/run-service.sh', 'seed'],
                          ['scripts/run-service.sh', 'catalog-sync', '--file',
                           self.env.get('MIY_OFFICIAL_APP_CATALOG', 'registry/apps/catalog.json')]])
        started = next(i for i, event in enumerate(events) if event['args'] == ['scripts/services.py', 'start'])
        imported = next(i for i, event in enumerate(events) if 'catalog-sync' in event['args'])
        self.assertLess(started, imported)

    def test_local_profile_without_arguments_preserves_optional_ca_and_browser_flags(self):
        for ca in (False, True):
            with self.subTest(ca=ca):
                self.log.unlink(missing_ok=True)
                if ca:
                    self.env['MIY_UP_TEST_CA'] = '1'
                result = subprocess.run(['bash', str(self.root / 'scripts/up.sh')],
                                        cwd=self.root.parent, env=self.env, capture_output=True,
                                        text=True, timeout=15)
                self.assertEqual(result.returncode, 0, result.stderr)
                events = [json.loads(line) for line in self.log.read_text().splitlines()]
                browser = next(e['args'] for e in events if e['name'] == 'docker' and e['args'][0] == 'run')
                self.assertIn('--add-host=host.docker.internal:host-gateway', browser)
                pem = str(self.root / '.local' / 'test CA.pem')
                self.assertEqual(pem + ':/miy-ca.crt:ro' in browser, ca)
                health = [e['args'] for e in events if e['name'] == 'curl' and e['args'][-1].endswith('/api/health')]
                self.assertEqual(len(health), 3)
                for args in health:
                    self.assertEqual(args[:-1], ['-fsS', '--cacert', pem] if ca else ['-fsS'])

    def test_operator_selected_catalog(self):
        self.env['MIY_OFFICIAL_APP_CATALOG'] = str(self.root / 'verified product catalog.json')
        self.run_setup([], 'env state', env_state='env state')

    def test_separate_relative_option(self):
        self.run_setup(['--state-dir', 'state with spaces'], 'state with spaces')

    def test_equals_relative_option(self):
        self.run_setup(['--state-dir=var/../state'], 'state')

    def test_relative_environment(self):
        self.run_setup([], 'env state', env_state='env state')

    def test_absolute_option(self):
        self.run_setup(['--state-dir', str(self.root / 'absolute state')], 'absolute state')

    def test_default_checkout_state(self):
        self.run_setup([], '.local')

    def test_custom_web_root_is_mounted_and_built_without_touching_default_dist(self):
        destination = self.root / 'custom portal'
        self.env['MIY_PLATFORM_WEB_DIR'] = str(self.root / 'wrong')
        self.run_setup(['--web-root', str(destination)], '.local')
        self.assertEqual((destination / 'index.html').read_text(), 'fixture platform')
        self.assertFalse((self.root / 'web/platform/dist').exists())
        commands = [json.loads(line)['args'] for line in self.log.read_text().splitlines()]
        self.assertNotIn(['build'], commands)
        self.assertIn(['--filter', '@miy/fixtures', 'build'], commands)

    def test_config_only_does_not_start_services_or_build(self):
        options = (['--check'], ['--output-dir', 'candidate'], ['--output-dir=candidate'],
                   ['-h'], ['--help'], ['-help'], ['-hh'])
        for index, extra in enumerate(options):
            with self.subTest(extra=extra):
                self.log.write_text('')
                result = subprocess.run(['bash', str(self.root / 'scripts/up.sh'),
                                         '--state-dir', f'state{index}', *extra],
                                        cwd=self.root, env=self.env, capture_output=True, text=True, timeout=15)
                self.assertEqual(result.returncode, 0, result.stderr)
                events = [json.loads(line) for line in self.log.read_text().splitlines()]
                self.assertEqual([(e['name'], e['args'][0]) for e in events],
                                 [('python3', '-c'), ('python3', 'scripts/bootstrap.py')])

    def test_explicit_option_overrides_environment(self):
        self.run_setup(['--state-dir=chosen'], 'chosen', env_state='ignored')
        self.assertFalse((self.root / 'ignored').exists())

    def test_path_resolution_failure_stops_before_any_setup(self):
        self.env.update({'MIY_STATE_DIR': 'state', 'MIY_UP_TEST_FAIL_NORMALIZATION': '1'})
        result = subprocess.run(['bash', str(self.root / 'scripts/up.sh')],
                                cwd=self.root.parent, env=self.env, capture_output=True,
                                timeout=15)
        self.assertEqual(result.returncode, 23)
        events = [json.loads(line) for line in self.log.read_text().splitlines()]
        self.assertEqual(len(events), 1)
        self.assertEqual(events[0]['args'][0], '-c')
        self.assertFalse((self.root / 'core-frame-path.txt').exists())

    def test_empty_explicit_paths_are_rejected_before_setup(self):
        for args in (['--state-dir', ''], ['--state-dir=']):
            with self.subTest(args=args):
                result = subprocess.run(['bash', str(self.root / 'scripts/up.sh'), *args],
                                        cwd=self.root.parent, env=self.env, capture_output=True,
                                        timeout=15)
                self.assertNotEqual(result.returncode, 0)
                self.assertFalse(self.log.exists())


if __name__ == '__main__':
    unittest.main()
