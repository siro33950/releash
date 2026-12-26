import argparse
import importlib.util
import json
import plistlib
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

spec = importlib.util.spec_from_file_location('macos_e2e', Path(__file__).with_name('macos-e2e.py'))
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


class ProductionTests(unittest.TestCase):
    def test_本番監視_新旧の実行名を両方監視する(self):
        # Given
        with tempfile.TemporaryDirectory() as directory:
            commands = []
            for index, name in enumerate(['Releash', 'Releash Preview'], start=10):
                bundle = Path(directory) / f'{name}.app'
                (bundle / 'Contents/MacOS').mkdir(parents=True)
                (bundle / 'Contents/Info.plist').write_bytes(plistlib.dumps({'CFBundleIdentifier': 'com.releash.macos'}))
                commands.append(str(bundle / 'Contents/MacOS' / name))
            class Library:
                pass
            library = Library()
            def pidpath(pid, buffer, _size):
                buffer.value = commands[pid - 10].encode()
                return len(buffer.value)
            library.proc_pidpath = pidpath
            output = '\n'.join(f'{i} Fri Nov 6 12:00:00 2026 S {command}' for i, command in enumerate(commands, 10))
            # When
            with patch.object(module.ctypes, 'CDLL', return_value=library), patch.object(module.subprocess, 'check_output', return_value=output):
                processes = module.production_processes()
            # Then
            self.assertEqual({pid for pid, _ in processes}, {10, 11})
            self.assertEqual(set(processes.values()), {'app'})


class UpdatedCliTests(unittest.TestCase):
    def test_更新用CLI_現在の版の次のpatchでビルドし元の版を変えない(self):
        # Given
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'proto').mkdir()
            (root / 'clients/cli').mkdir(parents=True)
            (root / 'Cargo.lock').write_text('')
            (root / 'rust-toolchain.toml').write_text('')
            manifest = '[workspace]\nmembers = ["server", "clients/cli"]\n\n[workspace.package]\nversion = "0.4.20"\n'
            (root / 'Cargo.toml').write_text(manifest)
            built = {}
            def build(command, *, cwd, **kwargs):
                workspace = cwd
                built['manifest'] = (workspace / 'Cargo.toml').read_text()
                binary = Path(command[command.index('--target-dir') + 1]) / 'aarch64-apple-darwin/debug/releash'
                binary.parent.mkdir(parents=True)
                binary.write_text('cli')
                return subprocess.CompletedProcess(command, 0, stdout=json.dumps({
                    'reason': 'compiler-artifact', 'target': {'name': 'releash'},
                    'executable': str(binary),
                }))
            # When
            with patch.object(module.subprocess, 'run', side_effect=build), patch.object(module.helpers, 'sign_development'):
                module.build_updated_cli(root)
            # Then
            self.assertIn('members = ["clients/cli"]', built['manifest'])
            self.assertIn('version = "0.4.21"', built['manifest'])
            self.assertEqual((root / 'Cargo.toml').read_text(), manifest)
            self.assertEqual((root / 'clients/macos/.build/Helpers/Update/releash').read_text(), 'cli')


class DestinationTests(unittest.TestCase):
    def run_main(self, home, **overrides):
        args = argparse.Namespace(**{'host': False, 'verify_production': False, 'retry': False, 'test': [],
                                     'result_bundle': Path(home) / 'Tests.xcresult', **overrides})
        with patch.dict(module.os.environ, {'TART_HOME': home}), \
                patch.object(module, 'LOCK', Path(home) / 'lock'), patch.object(module, 'run'), \
                patch.object(module, 'vm_test', return_value=0) as vm, \
                patch.object(module, 'monitored_test', return_value=0) as host:
            module.main(args)
        return vm.called, host.called

    def test_実行先_既定はVMで指定時と本番確認時は手元で実行する(self):
        # Given
        with tempfile.TemporaryDirectory() as home:
            (Path(home) / 'vms' / module.VM).mkdir(parents=True)
            # When / Then
            self.assertEqual(self.run_main(home), (True, False))
            self.assertEqual(self.run_main(home, host=True), (False, True))
            self.assertEqual(self.run_main(home, verify_production=True), (False, True))

    def test_実行先_VMが無ければ手元で実行せず作り方を示して失敗する(self):
        # Given
        with tempfile.TemporaryDirectory() as home:
            # When / Then
            with self.assertRaisesRegex(SystemExit, 'tart clone'):
                self.run_main(home)

    def test_VM実行_結果を回収できなければテストが成功しても失敗で終わりVMを止める(self):
        for tests, collected, expected in [(0, 2, 2), (65, 2, 65), (0, 0, 0)]:
            with self.subTest(tests=tests, collected=collected), tempfile.TemporaryDirectory() as directory:
                # Given
                commands = []
                def execute(command, **_kwargs):
                    commands.append(command)
                    status = {'xcodebuild': tests, 'tar': collected}.get(command[3] if len(command) > 3 else '', 0)
                    return subprocess.CompletedProcess(command, status)
                # When
                with patch.object(module, 'pack', return_value=Path('E2E.xctestrun')), \
                        patch.object(module, 'wait_for_vm'), patch.object(module.subprocess, 'Popen'), \
                        patch.object(module, 'run'), patch.object(module.shutil, 'move') as move, \
                        patch.object(module.subprocess, 'run', side_effect=execute):
                    status = module.vm_test(Path(directory), [], Path(directory) / 'Tests.xcresult')
                # Then
                self.assertEqual(status, expected)
                self.assertEqual(move.called, collected == 0)
                self.assertEqual(commands[-1], ['tart', 'stop', module.VM])


if __name__ == '__main__':
    unittest.main()
