#!/usr/bin/env python3
"""Exercise the online shell installer with isolated homes and HTTP packages."""
import hashlib
import http.server
import io
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import sys
import tarfile
import tempfile
import threading
import unicodedata
import unittest

ROOT = Path(__file__).resolve().parents[1]


class OnlineInstall(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="miy-online-test-")
        self.root = Path(self.temp.name)
        self.home = self.root / "home with spaces"
        self.home.mkdir()
        self.prefix = self.home / "bin with spaces"
        self.env = {**os.environ, "HOME": str(self.home), "SHELL": "/bin/bash",
                    "MIY_INSTALL_DIR": str(self.prefix), "MIY_CONFIG_DIR": str(self.home / "config")}
        for name in ("BASH_ENV", "ENV", "XDG_CONFIG_HOME", "ZDOTDIR"):
            self.env.pop(name, None)
        # Test the real packaged installer, with a tiny CLI to observe its calls.
        binary = b"""#!/usr/bin/env bash
if [ "$1" = --version ]; then
  if [ "${OBSERVE_VERSION:-}" = yes ]; then echo 'fixture version executed' >&2; fi
  echo 'miy 9.9.9'
  exit 0
fi
printf '%s\\n' "$@" >> "$HOME/cli-calls"
case "$*" in
  *'auth status') if [ -f "$HOME/config/signed-in-fixture" ]; then
    echo '{"ok":true,"data":{"authenticated":true}}'
  else
    echo '{"ok":false,"error":{"code":"login_required"}}'; exit 3
  fi ;;
  *) echo '{"ok":true,"data":{"setupRequired":false,"serverMismatch":false}}' ;;
esac
"""
        self.binary = binary
        self.binary_hash = hashlib.sha256(binary).hexdigest()
        buffer = io.BytesIO()
        with tarfile.open(fileobj=buffer, mode="w:gz") as archive:
            for name, data, mode in [("miy", binary, 0o755), ("install-cli.sh", (ROOT / "scripts/install-cli.sh").read_bytes(), 0o755), ("release.json", b"{}", 0o644)]:
                item = tarfile.TarInfo(name)
                item.size, item.mode = len(data), mode
                archive.addfile(item, io.BytesIO(data))
        self.package = buffer.getvalue()
        self.expected_hash = hashlib.sha256(self.package).hexdigest()
        self.response = self.package
        self.paths = []
        fixture = self

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                fixture.paths.append(self.path)
                self.send_response(200)
                self.end_headers()
                self.wfile.write(fixture.response)

            def log_message(self, *args):
                pass

        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()
        self.origin = f"http://127.0.0.1:{self.server.server_port}"
        self.script = self.root / "install.sh"
        self.render()

    def render(self):
        # Values use the same fixed template slots as Core; Rust separately
        # tests origin canonicalization, all targets, quoting and HTTP routes.
        cases = []
        for pattern, asset in [("Linux:x86_64", "linux-x64"), ("Linux:aarch64|Linux:arm64", "linux-arm64"), ("Darwin:x86_64", "mac-x64"), ("Darwin:arm64", "mac-arm64")]:
            cases.append(f"{pattern}) url={shlex.quote(self.origin + '/' + asset)}; sha256={self.expected_hash}; binary_sha256={self.binary_hash} ;;")
        script = (ROOT / "scripts/install-cli-online.sh").read_text()
        for marker, value in {"@MIY_SERVER@": shlex.quote(self.origin), "@MIY_VERSION@": "'9.9.9'", "# @MIY_ASSETS@": "\n".join(cases)}.items():
            script = script.replace(marker, value)
        self.script.write_text(script)

    def run_install(self, *args):
        return subprocess.run(["bash", str(self.script), *args], env=self.env, capture_output=True, text=True, timeout=30)

    def tearDown(self):
        self.server.shutdown()
        self.server.server_close()
        self.thread.join()
        self.temp.cleanup()

    def test_download_verify_register_and_idempotent_user_path(self):
        config = self.home / "config"
        config.mkdir()
        saved = config / "credentials.json"
        saved.write_text("existing-credential-sentinel")
        (config / "signed-in-fixture").touch()
        profile = self.home / ".profile"
        profile.write_text("# user's existing configuration\n")
        for _ in range(2):
            result = self.run_install()
            self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue((self.prefix / "miy").is_file())
        self.assertEqual(saved.read_text(), "existing-credential-sentinel")
        self.assertNotIn("existing-credential-sentinel", result.stdout + result.stderr)
        self.assertEqual(profile.read_text().count("# miy CLI"), 1)
        self.assertTrue(profile.read_text().startswith("# user's existing configuration\n"))
        calls = (self.home / "cli-calls").read_text()
        self.assertIn("context\ninit\n--url\n" + self.origin, calls)
        self.assertIn("auth\nstatus", calls)
        self.assertNotIn("auth\nlogin", calls)
        self.assertIn("Already signed in", result.stdout)
        self.assertNotIn("Next: miy auth login", result.stdout)
        self.assertEqual(len(self.paths), 2)

    def test_installed_command_already_resolves_without_profile_changes(self):
        profile = self.home / ".profile"
        profile.write_text("# keep this file intact\n")
        self.prefix.mkdir()
        alias = self.home / "한글 폴더"
        alias.symlink_to(self.prefix, target_is_directory=True)
        original_path = self.env["PATH"]
        for shell, entry in [("/bin/zsh", self.prefix), ("/bin/bash", alias), ("/bin/fish", self.prefix)]:
            with self.subTest(shell=shell):
                self.env.update(SHELL=shell, PATH=str(entry) + os.pathsep + original_path)
                result = self.run_install()
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertIn("already first on PATH", result.stdout)
                self.assertNotIn("updated PATH", result.stdout)
                self.assertEqual(profile.read_text(), "# keep this file intact\n")
                for item in [".bashrc", ".zshrc", ".config/fish/conf.d/miy.fish"]:
                    self.assertFalse((self.home / item).exists())

    @unittest.skipUnless(sys.platform == "darwin", "requires system macOS zsh")
    def test_persist_path_repairs_later_prefix_and_remains_idempotent(self):
        directory = self.home / "normal settings"
        directory.mkdir()
        profile = directory / ".zshrc"
        profile.write_text("# keep\n")
        self.env.update(SHELL="/bin/zsh", ZDOTDIR=str(directory))
        other = self.home / "second bin"
        check = ["/bin/zsh", "-ic", "command -v miy && miy --version"]
        for folder in [self.prefix, other]:
            self.assertEqual(self.run_install("--prefix", folder).returncode, 0)
            self.assertEqual(subprocess.check_output(check, env=self.env, text=True).splitlines()[-2:],
                             [str(folder / "miy"), "miy 9.9.9"])
        with profile.open("a") as f:
            f.write("# keep this comment\n")
        original = profile.read_bytes()
        self.env["PATH"] = str(other) + os.pathsep + self.env["PATH"]
        result = self.run_install()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(profile.read_bytes(), original)
        self.assertIn("--persist-path", result.stderr)
        self.assertNotIn("Open a new terminal to use the updated PATH", result.stdout)
        for _ in range(2):
            result = self.run_install("--persist-path")
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertTrue(profile.read_bytes().startswith(original))
            self.assertEqual(profile.read_text().count("# miy CLI"), 3)
            self.assertEqual(subprocess.check_output(check, env=self.env, text=True).splitlines()[-2:],
                             [str(self.prefix / "miy"), "miy 9.9.9"])

    @unittest.skipUnless(sys.platform == "darwin", "requires system macOS zsh")
    def test_persist_path_after_an_indirect_startup_command(self):
        directory = self.home / "settings"
        directory.mkdir()
        self.env.update(SHELL="/bin/zsh", ZDOTDIR=str(directory))
        first = self.run_install()
        self.assertEqual(first.returncode, 0, first.stderr)
        profile = directory / ".zshrc"
        other = self.home / "other"
        other.mkdir()
        (other / "miy").write_text("#!/bin/sh\necho 'miy 0.0.1'\n")
        (other / "miy").chmod(0o755)
        marker = self.home / "loaded"
        (self.home / "custom").write_text(f'export PATH={shlex.quote(str(other))}:"$PATH"\ntouch "$HOME/loaded"\n')
        with profile.open("a") as f:
            f.write('source "$HOME/custom"\n')
        original = profile.read_bytes()
        check = ["/bin/zsh", "-ic", "command -v miy && miy --version"]
        self.assertEqual(subprocess.check_output(check, env=self.env, text=True).splitlines()[-1], "miy 0.0.1")
        marker.unlink()
        for _ in range(2):
            result = self.run_install("--persist-path")
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertFalse(marker.exists(), "installer evaluated a startup command")
            self.assertTrue(profile.read_bytes().startswith(original))
            self.assertEqual(profile.read_text().count("# miy CLI"), 2)
        self.assertEqual(subprocess.check_output(check, env=self.env, text=True).splitlines()[-2:],
                         [str(self.prefix / "miy"), "miy 9.9.9"])
        self.assertTrue(marker.exists())
        self.assertIn("command -v miy", result.stdout.split("Open a new terminal")[-1])

    def test_temporary_path_can_be_persisted_explicitly(self):
        original = self.env["PATH"]
        profile = self.home / ".bashrc"
        profile.write_text("# existing user preference\n")
        self.env["PATH"] = str(self.prefix) + os.pathsep + original
        self.env["SHELL"] = "/bin/bash"
        result = self.run_install()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("new terminal and run: command -v miy", result.stdout)
        self.assertIn("--persist-path", result.stdout)
        command, = [line for line in result.stdout.splitlines() if line.startswith("curl -fsSL ")]
        self.assertEqual(shlex.split(command), [
            "curl", "-fsSL", self.origin + "/api/v1/cli/install.sh", "|", "bash", "-s", "--",
            "--persist-path", "--prefix", str(self.prefix),
        ])
        self.assertEqual(profile.read_text(), "# existing user preference\n")
        for _ in range(2):
            result = self.run_install("--persist-path")
            self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue(profile.read_text().startswith("# existing user preference\n"))
        self.assertEqual(profile.read_text().count("# miy CLI"), 1)
        shell = subprocess.run(["bash", "--noprofile", "--norc", "-c",
                                'source "$HOME/.bashrc"; command -v miy; miy --version'],
                               text=True, capture_output=True, timeout=10, env={**self.env, "PATH": original})
        self.assertEqual(shell.returncode, 0, shell.stderr)
        self.assertEqual(shell.stdout.splitlines(), [str(self.prefix / "miy"), "miy 9.9.9"])

    def test_conflicting_profile_options_leave_everything_alone(self):
        for args in [("--persist-path", "--no-modify-path"), ("--no-modify-path", "--persist-path")]:
            result = self.run_install(*args)
            self.assertEqual(result.returncode, 2)
            self.assertIn("Choose either", result.stderr)
            self.assertEqual(self.paths, [])

    def test_file_installer_explains_a_different_active_copy_without_editing_profiles(self):
        binary = self.root / "miy"
        binary.write_bytes(self.binary)
        binary.chmod(0o755)
        other = self.home / "earlier"
        other.mkdir()
        executable = other / "miy"
        executable.write_text("#!/bin/sh\nexit 9\n")
        executable.chmod(0o755)
        profile = self.home / ".zshrc"
        profile.write_text("# user settings\n")
        original = self.env["PATH"]
        for first, warn in [(other, True), (self.prefix, False)]:
            self.env.update(SHELL="/bin/zsh", PATH=os.pathsep.join([str(first), str(self.prefix), original]))
            result = subprocess.run(["bash", ROOT / "scripts/install-cli.sh", "--from", binary,
                                     "--server", self.origin, "--no-input"], env=self.env,
                                    capture_output=True, text=True, timeout=30)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual("another miy is earlier" in result.stderr, warn)
            self.assertIn("command -v miy", result.stdout)
            self.assertEqual(profile.read_text(), "# user settings\n")
            self.assertEqual(executable.read_text(), "#!/bin/sh\nexit 9\n")
        export = next(line.split(": ", 1)[1] for line in result.stdout.splitlines() if "export PATH=" in line)
        self.assertTrue(export.startswith("export PATH="))

    def test_earlier_command_on_path_still_needs_the_installed_prefix(self):
        older = self.home / "old-bin"
        older.mkdir()
        shadow = older / "miy"
        shadow.write_text("#!/bin/sh\nexit 99\n")
        shadow.chmod(0o755)
        self.env.update(SHELL="/bin/zsh", PATH=os.pathsep.join([str(older), str(self.prefix), self.env["PATH"]]))
        result = self.run_install()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertNotIn("already first on PATH", result.stdout)
        self.assertIn("updated PATH", result.stdout)
        self.assertEqual((self.home / ".zshrc").read_text().count("# miy CLI"), 1)

    def test_newer_local_cli_needs_explicit_downgrade(self):
        self.prefix.mkdir()
        installed = self.prefix / "miy"
        for version in ("10.0.0", "9.10.0", "9.9.10", "9.9.12345678901234567890"):
            with self.subTest(version=version):
                original = f"#!/bin/sh\necho 'miy {version}'\n"
                installed.write_text(original)
                installed.chmod(0o755)
                result = self.run_install()
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("--allow-downgrade", result.stderr)
                self.assertEqual(installed.read_text(), original)
                self.assertFalse((self.home / ".profile").exists())
                self.assertFalse((self.home / "cli-calls").exists())
        result = self.run_install("--allow-downgrade", "--no-modify-path")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(hashlib.sha256(installed.read_bytes()).hexdigest(), self.binary_hash)
        self.assertFalse((self.home / ".profile").exists())

    def test_compare_exact_target_and_print_a_usable_path(self):
        self.prefix = self.home / "MIY user's bin"
        self.prefix.mkdir()
        installed = self.prefix / "miy"
        for version in ("8.20.0", "9.8.42", "9.9.8"):
            with self.subTest(version=version):
                installed.write_text(f"#!/bin/sh\necho 'miy {version}'\n")
                installed.chmod(0o755)
                result = self.run_install("--prefix", str(self.prefix), "--no-modify-path")
                self.assertEqual(result.returncode, 0, result.stderr)
        final = result.stdout.splitlines()[-1].split(": ", 1)[1]
        self.assertEqual(shlex.split(final), [str(installed), "auth", "login"])
        line = next(line for line in result.stdout.splitlines() if "export PATH=" in line)
        path = line.split(": ", 1)[1]
        which = subprocess.run(["bash", "-c", path + "\ncommand -v miy"], env=self.env,
                               text=True, capture_output=True, check=True)
        self.assertEqual(which.stdout.strip(), str(installed))
        self.assertFalse((self.home / ".profile").exists())

    def test_unicode_install_instructions_and_profiles(self):
        # macOS Bash 3.2 can mix octal escapes with individual UTF-8 bytes in %q.
        self.env.update(SHELL="/bin/zsh", LC_ALL="en_US.UTF-8" if sys.platform == "darwin" else "C.UTF-8")
        prefix = self.home / "연구팀 '공용' $미정 (임시)! & ~ \\파일"
        self.env["MIY_INSTALL_DIR"] = str(prefix)
        profile = self.home / ".zshrc"
        profile.write_text("# 기존 설정\n")
        for _ in range(2):
            result = self.run_install()
            self.assertEqual(result.returncode, 0, result.stderr)
        lines = result.stdout.splitlines()
        checks = [line.split(": ", 1)[1] for line in lines if line.startswith("Check this installation now: ")]
        self.assertEqual(len(checks), 2)  # package and online wrapper
        login = lines[-1].split(": ", 1)[1]
        self.assertEqual(shlex.split(login), [str(prefix / "miy"), "auth", "login"])
        export = next(line.split(": ", 1)[1] for line in lines if "export PATH=" in line)
        for path in (profile, self.home / ".profile"):
            self.assertEqual(path.read_text().splitlines().count(export), 1)
        self.assertTrue(profile.read_text().startswith("# 기존 설정\n"))
        shells = [["bash", "--noprofile", "--norc"]]
        if shutil.which("zsh"):
            shells.append(["zsh", "-f"])
        for shell in shells:
            for cmd in [*checks, export + "\nmiy --version", 'source "$HOME/.zshrc"\nmiy --version']:
                probe = subprocess.run([*shell, "-c", cmd], env=self.env, check=True,
                                       text=True, capture_output=True, timeout=10)
                self.assertEqual(probe.stdout, "miy 9.9.9\n")

    def test_invalid_zdotdir_is_not_created_or_resolved_in_the_current_directory(self):
        for directory in ("", str(self.home / "missing"), "relative-zsh"):
            with self.subTest(directory=directory):
                self.env.update(SHELL="/bin/zsh", ZDOTDIR=directory)
                result = subprocess.run(["bash", self.script], cwd=self.home, env=self.env,
                                        capture_output=True, text=True, timeout=30)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertIn("Check ZDOTDIR", result.stderr)
                self.assertIn("export PATH=", result.stdout)
                self.assertNotIn("Open a new terminal", result.stdout)
                self.assertFalse((self.home / ".zshrc").exists())
                self.assertFalse((self.home / "missing").exists())
                self.assertFalse((self.home / "relative-zsh").exists())

    @unittest.skipUnless(sys.platform == "darwin", "requires system macOS zsh and UTF-8-MAC")
    def test_mac_zsh_directory_hint_is_safe_and_usable(self):
        self.env.update(SHELL="/bin/zsh", LANG="en_US.UTF-8")
        for name, same in [("새 직원 홈", True), ("새 직원 '설정' $환경", False),
                           ("포털/새 직원 홈/설정", False), ("テスト", False)]:
            with self.subTest(name=name):
                directory = self.root / name
                directory.mkdir(parents=True)
                home = directory.parent if "/" in name else (directory if same else self.home)
                self.env.update(HOME=str(home), ZDOTDIR=str(directory))
                marker = directory / "profile-read"
                profile = directory / ".zshrc"
                profile.write_text('touch ' + shlex.quote(str(marker)) + '\n')
                result = self.run_install()
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertIn("may skip .zshrc", result.stderr)
                self.assertNotIn("Open a new terminal", result.stdout)
                self.assertFalse(marker.exists(), "installer ran custom startup code")
                self.assertEqual(profile.read_text().count("# miy CLI"), 1)
                hints = [line.removeprefix("Check your startup files: ") for line in result.stdout.splitlines()
                         if line.startswith("Check your startup files: ")]
                if name == "テスト":
                    # UTF-8-MAC leaves the same problematic bytes in this path.
                    self.assertEqual(hints, [])
                    export = next(line.split(": ", 1)[1] for line in result.stdout.splitlines()
                                  if "export PATH=" in line)
                    checked = subprocess.run(["/bin/zsh", "-f", "-c", export + "\ncommand -v miy && miy --version"],
                                             env=self.env, capture_output=True, text=True, timeout=15)
                    self.assertEqual(checked.returncode, 0, checked.stderr)
                    self.assertEqual(checked.stdout.splitlines()[-2:], [str(self.prefix / "miy"), "miy 9.9.9"])
                    self.assertFalse(marker.exists())
                    continue
                self.assertEqual(len(hints), 1)
                self.assertEqual("-u ZDOTDIR" in hints[0], same)
                # Affected systems skip the unmodified startup file. If zsh
                # is fixed, the control must load the command correctly too.
                control = subprocess.run(["/bin/zsh", "-ilc", "command -v miy && miy --version"],
                                         env=self.env, input="", capture_output=True, text=True, timeout=15)
                if marker.exists():
                    self.assertEqual(control.returncode, 0, control.stderr)
                    self.assertEqual(control.stdout.splitlines()[-2:], [str(self.prefix / "miy"), "miy 9.9.9"])
                    marker.unlink()
                command = unicodedata.normalize("NFC", hints[0]) + " -c 'command -v miy && miy --version'"
                checked = subprocess.run(["/bin/zsh", "-f", "-c", command], env=self.env,
                                         input="", capture_output=True, text=True, timeout=15)
                self.assertEqual(checked.returncode, 0, checked.stderr)
                self.assertTrue(marker.exists())
                self.assertEqual(checked.stdout.splitlines()[-2:], [str(self.prefix / "miy"), "miy 9.9.9"])

    @unittest.skipUnless(sys.platform == "darwin", "requires system macOS Bash and zsh")
    def test_zdotdir_notice_when_path_is_temporary_or_profiles_are_disabled(self):
        directory = self.home / "새 직원 설정"
        directory.mkdir()
        profile = directory / ".zshrc"
        profile.write_text("# existing settings\n")
        original = self.env["PATH"]
        self.env.update(SHELL="/bin/zsh", ZDOTDIR=str(directory), LC_ALL="en_US.UTF-8",
                        PATH=str(self.prefix) + os.pathsep + original)
        for args in [(), ("--no-modify-path",)]:
            with self.subTest(args=args):
                result = self.run_install(*args)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(result.stderr.count("may skip .zshrc"), 1)
                self.assertEqual(profile.read_text(), "# existing settings\n")
                self.assertFalse((self.home / ".profile").exists())
                diagnostic, = [line.removeprefix("Check your startup files: ") for line in result.stdout.splitlines()
                               if line.startswith("Check your startup files: ")]
                command = diagnostic + " -c 'print -r -- $PATH'"
                simulated = subprocess.run(["/bin/zsh", "-f", "-c", command], env=self.env,
                                           input="", capture_output=True, text=True, timeout=15)
                self.assertEqual(simulated.returncode, 0, simulated.stderr)
                self.assertNotIn(str(self.prefix), simulated.stdout.splitlines()[-1].split(os.pathsep))
                hint, = [line.removeprefix("Try a new shell once: ") for line in result.stdout.splitlines()
                         if line.startswith("Try a new shell once: ")]
                command = hint + " -c 'command -v miy && miy --version'"
                checked = subprocess.run(["/bin/zsh", "-f", "-c", command], env={**self.env, "PATH": original},
                                         input="", capture_output=True, text=True, timeout=15)
                self.assertEqual(checked.returncode, 0, checked.stderr)
                self.assertEqual(checked.stdout.splitlines()[-2:], [str(self.prefix / "miy"), "miy 9.9.9"])

    @unittest.skipUnless(sys.platform == "darwin", "requires macOS zsh and UTF-8-MAC")
    def test_one_time_shell_keeps_installed_version_when_profile_prepends_old_cli(self):
        directory = self.home / "새 직원 설정"
        directory.mkdir()
        old = self.home / "other bin"
        old.mkdir()
        (old / "miy").write_text("#!/bin/sh\necho 'miy 0.0.1'\n")
        (old / "miy").chmod(0o755)
        profile = directory / ".zshrc"
        original = f'export PATH={shlex.quote(str(old))}:"$PATH"\n'
        profile.write_text(original)
        binary = self.root / "miy"
        binary.write_bytes(self.binary)
        binary.chmod(0o755)
        self.env.update(SHELL="/bin/zsh", ZDOTDIR=str(directory), LC_ALL="en_US.UTF-8")
        for mode in ("online", "file"):
            with self.subTest(mode=mode):
                result = self.run_install("--no-modify-path") if mode == "online" else subprocess.run(
                    ["bash", ROOT / "scripts/install-cli.sh", "--from", binary, "--server", self.origin, "--no-input"],
                    env=self.env, capture_output=True, text=True, timeout=30)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(profile.read_text(), original)
                hint, = [line.removeprefix("Try a new shell once: ") for line in result.stdout.splitlines()
                         if line.startswith("Try a new shell once: ")]
                command = unicodedata.normalize("NFC", hint) + " -c 'command -v miy && miy --version'"
                checked = subprocess.run(["/bin/zsh", "-f", "-c", command], env=self.env,
                                         input="", capture_output=True, text=True, timeout=15)
                self.assertEqual(checked.returncode, 0, checked.stderr)
                self.assertEqual(checked.stdout.splitlines()[-2:], [str(self.prefix / "miy"), "miy 9.9.9"])
                self.assertIn("skips user startup files", result.stdout)

    @unittest.skipUnless(sys.platform == "darwin", "requires system macOS Bash and zsh")
    def test_existing_legacy_entry_and_mac_zdotdir_both_explain_recovery(self):
        directory = self.home / "새 직원 설정"
        directory.mkdir()
        self.env.update(SHELL="/bin/zsh", ZDOTDIR=str(directory), LC_ALL="en_US.UTF-8",
                        MIY_INSTALL_DIR=str(self.home / "사용자 설치"))
        old = subprocess.check_output(
            ["/bin/bash", "-c", """printf 'export PATH=%q:"$PATH"' "$MIY_INSTALL_DIR" """], env=self.env)
        profile = directory / ".zshrc"
        profile.write_bytes(old + b"\n")
        result = self.run_install()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("may skip .zshrc", result.stderr)
        self.assertIn("export PATH=", result.stdout)
        self.assertEqual(profile.read_bytes(), old + b"\n")
        if b"$'" in old:
            self.assertIn("Kept an older MIY entry", result.stderr)
            self.assertNotIn("Check your startup files", result.stdout)

    def test_relative_prefix_is_rejected_before_installing_or_updating_path(self):
        for installer in (self.script, ROOT / "scripts/install-cli.sh"):
            with self.subTest(installer=installer.name):
                result = subprocess.run(["bash", str(installer), "--prefix", "tools", "--no-input"]
                                        if installer != self.script else ["bash", str(installer), "--prefix", "tools"],
                                        env=self.env, cwd=self.home, capture_output=True, text=True, timeout=15)
                self.assertEqual(result.returncode, 2)
                self.assertIn("absolute path", result.stderr)
                self.assertEqual(list(self.home.iterdir()), [])
                self.assertEqual(self.paths, [])

    @unittest.skipUnless(sys.platform == "darwin", "requires macOS zsh and UTF-8-MAC")
    def test_file_install_mac_zsh_hint_needs_no_startup_edits(self):
        binary = self.root / "miy"
        binary.write_bytes(self.binary)
        binary.chmod(0o755)
        for name, same in [("새 직원 홈", True), ("새 직원 '설정' $환경", False)]:
            with self.subTest(name=name):
                directory = self.root / name
                directory.mkdir()
                marker = directory / "ran"
                profile = directory / ".zshrc"
                content = "touch " + shlex.quote(str(marker)) + "\n"
                profile.write_text(content)
                self.env.update(HOME=str(directory if same else self.home), ZDOTDIR=str(directory),
                                SHELL="/bin/zsh", LANG="en_US.UTF-8")
                result = subprocess.run(["bash", ROOT / "scripts/install-cli.sh", "--from", binary,
                                         "--server", self.origin, "--no-input"],
                                        env=self.env, capture_output=True, text=True, timeout=30)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(profile.read_text(), content)
                self.assertIn("before zsh starts", result.stderr)
                self.assertFalse(marker.exists())
                hint, = [line.removeprefix("Try a new shell once: ") for line in result.stdout.splitlines()
                         if line.startswith("Try a new shell once: ")]
                self.assertIn("skips user startup files", result.stdout)
                command = unicodedata.normalize("NFC", hint) + " -c 'command -v miy && miy --version'"
                checked = subprocess.run(["/bin/zsh", "-f", "-c", command], env=self.env,
                                         input="", capture_output=True, text=True, timeout=15)
                self.assertEqual(checked.returncode, 0, checked.stderr)
                self.assertFalse(marker.exists())
                self.assertEqual(checked.stdout.splitlines()[-2:], [str(self.prefix / "miy"), "miy 9.9.9"])
                diagnostic, = [line.removeprefix("Check your startup files: ") for line in result.stdout.splitlines()
                               if line.startswith("Check your startup files: ")]
                self.assertEqual("-u ZDOTDIR" in diagnostic, same)
                checked = subprocess.run(["/bin/zsh", "-f", "-c", diagnostic + " -c true"], env=self.env,
                                         input="", capture_output=True, text=True, timeout=15)
                self.assertEqual(checked.returncode, 0, checked.stderr)
                self.assertTrue(marker.exists())

    @unittest.skipUnless(sys.platform == "darwin", "macOS signing messages")
    def test_signing_notices_precede_execution_in_both_installers(self):
        # Simulated status output for our Bash fixture. No system signing or
        # quarantine setting is touched. Release signatures are checked separately.
        binary = self.root / "miy"
        binary.write_bytes(self.binary)
        binary.chmod(0o755)
        probe = self.root / "fixture-status"
        probe.write_text("""#!/usr/bin/env bash
if [ "$1" = --verify ]; then [ "$CASE" != invalid ]; exit; fi
case "$CASE" in
  unavailable) exit 1 ;;
  adhoc) echo Signature=adhoc >&2 ;;
  *) echo "Signature size=1" >&2 ;;
esac
""")
        probe.chmod(0o755)
        for online in [True, False]:
            src = self.script if online else ROOT / "scripts/install-cli.sh"
            installer = self.root / "fixture-installer.sh"
            installer.write_text(src.read_text().replace("/usr/bin/codesign", shlex.quote(str(probe))))
            args = [] if online else ["--from", str(binary), "--server", self.origin, "--no-input"]
            for case, message in [("unavailable", "may be unsigned"), ("adhoc", "ad hoc signature"),
                                  ("signed", "does not check Apple notarization"),
                                  ("invalid", "signature verification failed")]:
                with self.subTest(online=online, case=case):
                    prefix = self.root / f"test-{online}-{case}"
                    done = subprocess.run(["bash", installer, "--prefix", prefix, *args],
                                          env=dict(self.env, CASE=case, OBSERVE_VERSION="yes"), stdout=subprocess.PIPE,
                                          stderr=subprocess.STDOUT, text=True, timeout=30)
                    self.assertEqual(done.stdout.count(message), 1, done.stdout)
                    if case == "invalid":
                        self.assertNotEqual(done.returncode, 0)
                        self.assertNotIn("fixture version executed", done.stdout)
                        self.assertFalse(prefix.exists())
                    else:
                        self.assertEqual(done.returncode, 0, done.stdout)
                        self.assertLess(done.stdout.index(message), done.stdout.index("fixture version executed"))

    def test_file_install_rejects_directory_link_or_non_executable_target(self):
        self.prefix.mkdir()
        target = self.prefix / "miy"
        other = self.home / "untouched"
        other.write_text("keep")
        for kind in ["directory", "link", "document"]:
            with self.subTest(kind=kind):
                if kind == "directory":
                    target.mkdir()
                elif kind == "link":
                    target.symlink_to(other)
                else:
                    target.write_text("existing")
                result = subprocess.run(["bash", str(ROOT / "scripts/install-cli.sh"), "--from", "/bin/false",
                                         "--no-input"], env=self.env, capture_output=True, text=True, timeout=15)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("not a regular executable", result.stderr)
                self.assertEqual(other.read_text(), "keep")
                self.assertEqual(list(self.prefix.iterdir()), [target])
                if kind == "directory":
                    target.rmdir()
                else:
                    self.assertTrue(target.is_symlink() if kind == "link" else target.read_text() == "existing")
                    target.unlink()

    def test_existing_non_ascii_path_entry_is_not_duplicated(self):
        self.env.update(SHELL="/bin/zsh", LC_ALL="en_US.UTF-8" if sys.platform == "darwin" else "C.UTF-8")
        self.env["MIY_INSTALL_DIR"] = str(self.home / "사용자 설치")
        # Generate exactly what the previous installer wrote, even if the
        # terminal's Bash emits bytes that a UTF-8 reader would reject.
        old = subprocess.check_output(
            ["bash", "-c", """printf 'export PATH=%q:"$PATH"' "$MIY_INSTALL_DIR" """], env=self.env)
        profile = self.home / ".zshrc"
        before = b"# existing\n# miy CLI\n" + old + b"\n"
        profile.write_bytes(before)
        result = self.run_install()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(profile.read_bytes(), before)
        current = next(line.split(": ", 1)[1] for line in result.stdout.splitlines() if "export PATH=" in line)
        if current.encode() != old and b"$'" in old:
            self.assertIn("Kept an older MIY entry", result.stderr)
            self.assertIn(current, result.stderr)
            self.assertNotIn("Open a new terminal", result.stdout)
        else:
            self.assertNotIn("Kept an older", result.stderr)

    def test_existing_ascii_fish_path_is_kept_without_warning(self):
        self.env["SHELL"] = "/bin/fish"
        profile = self.home / ".config/fish/conf.d/miy.fish"
        profile.parent.mkdir(parents=True)
        old = subprocess.check_output(
            ["bash", "-c", """printf 'fish_add_path -- %q' "$MIY_INSTALL_DIR" """], env=self.env) + b"\n"
        profile.write_bytes(old)
        result = self.run_install()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertNotIn("Kept an older", result.stderr)
        self.assertEqual(profile.read_bytes(), old)

    def test_fish_profile_escapes_backslashes_and_quotes_once(self):
        self.env["SHELL"] = "/bin/fish"
        prefix = self.home / "본부 '개발팀' \\ \\\\ \\' $예산 &"
        for _ in range(2):
            result = self.run_install("--prefix", str(prefix))
            self.assertEqual(result.returncode, 0, result.stderr)
        lines = (self.home / ".config/fish/conf.d/miy.fish").read_text().splitlines()
        escaped = str(prefix).replace("\\", "\\\\").replace("'", "\\'")
        self.assertEqual([line for line in lines if line and not line.startswith("#")],
                         [f"fish_add_path --path --move -- '{escaped}'"])

    def test_persist_path_upgrades_existing_fish_entry_once(self):
        self.env["SHELL"] = "/bin/fish"
        profile = self.home / ".config/fish/conf.d/miy.fish"
        profile.parent.mkdir(parents=True)
        old = f"fish_add_path -- '{self.prefix}'\n"
        profile.write_text(old)
        result = self.run_install()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(profile.read_text(), old)
        for _ in range(2):
            result = self.run_install("--persist-path")
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertTrue(profile.read_text().startswith(old))
            self.assertEqual(profile.read_text().count("fish_add_path --path --move -- "), 1)

    def test_reject_unrepresentable_path_before_installing(self):
        binary = self.root / "miy"
        binary.write_bytes(self.binary)
        binary.chmod(0o755)
        for character in (":", "\r", "\n", "\x1b"):
            prefix = self.home / ("invalid" + character + "prefix")
            for installer in ([self.script], [ROOT / "scripts/install-cli.sh", "--from", binary, "--no-input"]):
                with self.subTest(character=character, installer=installer[0].name):
                    result = subprocess.run(["bash", *installer, "--prefix", prefix],
                                            env=self.env, capture_output=True, timeout=30)
                    self.assertEqual(result.returncode, 2)
                    self.assertIn(b"directory", result.stderr)
                    self.assertFalse(prefix.exists())
        self.assertFalse(self.paths)
        self.assertFalse((self.home / "cli-calls").exists())
        self.assertFalse((self.home / ".profile").exists())

    def test_unrecognized_target_is_preserved(self):
        self.prefix.mkdir()
        installed = self.prefix / "miy"
        for version in ("unrecognized", "miy 9.9.9-preview", "miy 9.10.0 invalid"):
            original = f"#!/bin/sh\necho '{version}'\n"
            installed.write_text(original)
            installed.chmod(0o755)
            result = self.run_install()
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("Cannot compare", result.stderr)
            self.assertEqual(installed.read_text(), original)
        installed.unlink()
        installed.symlink_to(self.home / "other")
        self.assertNotEqual(self.run_install().returncode, 0)
        self.assertTrue(installed.is_symlink())
        self.assertFalse((self.home / "cli-calls").exists())

    def test_archive_tamper_preserves_existing_install(self):
        self.prefix.mkdir()
        installed = self.prefix / "miy"
        installed.write_text("old binary")
        self.response = b"tampered archive"
        result = self.run_install()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("checksum mismatch", result.stderr)
        self.assertEqual(installed.read_text(), "old binary")
        self.assertFalse((self.home / "cli-calls").exists())
        self.assertFalse((self.home / ".profile").exists())

    def test_binary_hash_checked_before_any_execution(self):
        self.binary_hash = "0" * 64
        self.render()
        result = self.run_install()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("binary checksum mismatch", result.stderr)
        self.assertFalse((self.home / "cli-calls").exists())
        self.assertFalse(self.prefix.exists())

    def test_platform_selection_and_no_profile_changes(self):
        tools = self.root / "tools"
        tools.mkdir()
        uname = tools / "uname"
        uname.write_text('#!/bin/sh\ncase "$1" in -s) echo Darwin;; -m) echo arm64;; esac\n')
        uname.chmod(0o755)
        self.env["PATH"] = str(tools) + os.pathsep + self.env["PATH"]
        result = self.run_install("--no-modify-path")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.paths, ["/mac-arm64"])
        self.assertIn(" auth login", result.stdout)
        login = next(line for line in result.stdout.splitlines() if line.startswith("Next: "))
        self.assertEqual(shlex.split(login[6:]), [str(self.prefix / "miy"), "auth", "login"])
        self.assertFalse((self.home / ".profile").exists())
        uname.write_text('#!/bin/sh\necho unsupported\n')
        result = self.run_install()
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(self.paths, ["/mac-arm64"])


if __name__ == "__main__":
    unittest.main()
