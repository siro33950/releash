import argparse
import ctypes
import fcntl
import importlib.util
import json
import os
import plistlib
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time
import tomllib

ROOT = Path(__file__).resolve().parents[2]
LOCK = Path(tempfile.gettempdir()) / f'releash-macos-e2e-{os.getuid()}.lock'
VM = 'releash-e2e'
VM_SHARE = '/Volumes/My Shared Files/e2e'
VM_SETUP = f'''E2E 用の VM {VM} が {{home}} にありません。次のコマンドで作成してください（取得は約 70 GB）。
  brew install openai/tools/tart
  tart clone ghcr.io/cirruslabs/macos-golden-gate-xcode:27.3 {VM}
  tart set {VM} --cpu 8 --memory 16384 --display 1920x1080
VM を別の場所に置いている場合は TART_HOME を指定してください。手元の画面で実行する場合は --host を付けてください。'''
_spec = importlib.util.spec_from_file_location('macos_helpers', Path(__file__).with_name('macos-helpers.py'))
helpers = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(helpers)


def run(command, root, **kwargs):
    return subprocess.run(command, cwd=root, check=True, **kwargs)


def output(command, root):
    return subprocess.check_output(command, cwd=root, text=True).strip()


def build_fixture(root):
    build = subprocess.run([
        'cargo', 'build', '--locked', '-p', 'releashd', '--features', 'test-support',
        '--bin', 'releash-agent-tui-fixture', '--message-format=json-render-diagnostics',
    ], cwd=root, check=True, stdout=subprocess.PIPE, text=True)
    artifacts = [json.loads(line) for line in build.stdout.splitlines()]
    executables = [artifact['executable'] for artifact in artifacts
                   if artifact.get('reason') == 'compiler-artifact'
                   and artifact['target']['name'] == 'releash-agent-tui-fixture'
                   and artifact.get('executable')]
    if len(executables) != 1:
        raise ValueError('Cargo did not report one TUI fixture executable')
    helpers.sign_development([executables[0]])
    manifest = root / 'clients/macos/.build/agent-tui-fixture.json'
    manifest.parent.mkdir(parents=True, exist_ok=True)
    manifest.write_text(json.dumps({'executable': executables[0]}))


def build_updated_cli(root):
    manifest = (root / 'Cargo.toml').read_text()
    version = tomllib.loads(manifest)['workspace']['package']['version']
    major, minor, patch = version.split('.')
    updated = f'{major}.{minor}.{int(patch) + 1}'
    build = root / 'clients/macos/.build'
    with tempfile.TemporaryDirectory(prefix='releash-update-cli-') as directory:
        workspace = Path(directory)
        shutil.copytree(root / 'proto', workspace / 'proto')
        shutil.copytree(root / 'clients/cli', workspace / 'clients/cli')
        shutil.copy(root / 'Cargo.lock', workspace)
        shutil.copy(root / 'rust-toolchain.toml', workspace)
        manifest = re.sub(r'^members = .*$', 'members = ["clients/cli"]', manifest, flags=re.M)
        (workspace / 'Cargo.toml').write_text(manifest.replace(f'version = "{version}"', f'version = "{updated}"', 1))
        target = build / 'UpdateCLI'
        result = subprocess.run([
            'cargo', 'build', '-p', 'releash', '--bin', 'releash', '--target-dir', str(target),
            '--message-format=json-render-diagnostics',
        ], cwd=workspace, check=True, stdout=subprocess.PIPE, text=True)
        artifacts = [json.loads(line) for line in result.stdout.splitlines()]
        executables = [artifact['executable'] for artifact in artifacts
                       if artifact.get('reason') == 'compiler-artifact'
                       and artifact['target']['name'] == 'releash'
                       and artifact.get('executable')]
        if len(executables) != 1:
            raise ValueError('Cargo did not report one CLI executable')
    output = build / 'Helpers/Update/releash'
    output.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(executables[0], output)
    helpers.sign_development([output])


def production_processes():
    library = ctypes.CDLL('/usr/lib/libproc.dylib')
    library.proc_pidpath.argtypes = [ctypes.c_int, ctypes.c_void_p, ctypes.c_uint32]
    library.proc_pidpath.restype = ctypes.c_int
    processes = {}
    for line in subprocess.check_output(['ps', '-axo', 'pid=,lstart=,stat=,comm='], text=True).splitlines():
        fields = line.split(None, 7)
        pid, started, status, command = int(fields[0]), tuple(fields[1:6]), fields[6], fields[7]
        if 'Z' in status or Path(command).name not in {'Releash', 'Releash Preview', 'releashd'}:
            continue
        buffer = ctypes.create_string_buffer(4096)
        if library.proc_pidpath(pid, buffer, len(buffer)) <= 0:
            continue
        executable = Path(os.fsdecode(buffer.value))
        bundle = next((parent for parent in executable.parents if parent.suffix == '.app'), None)
        if bundle is None:
            continue
        with (bundle / 'Contents/Info.plist').open('rb') as file:
            info = plistlib.load(file)
        if info['CFBundleIdentifier'] == 'com.releash.macos':
            role = 'server' if executable.name == 'releashd' else 'app'
            processes[(pid, started)] = role
    return processes


def monitored_test(command, macos, require_production):
    before = production_processes()
    if require_production and set(before.values()) != {'app', 'server'}:
        raise ValueError('Production Releash app and server must already be running')
    if before:
        print(f'Production processes before E2E: {before}', flush=True)
    with subprocess.Popen(command, cwd=macos) as process:
        while True:
            current = production_processes()
            if not before.keys() <= current.keys():
                process.terminate()
                raise RuntimeError('Production Releash process exited or restarted during E2E')
            try:
                status = process.wait(timeout=0.5)
                break
            except subprocess.TimeoutExpired:
                pass
    if not before.keys() <= production_processes().keys():
        raise RuntimeError('Production Releash process exited or restarted after E2E teardown')
    if before:
        print(f'Production processes preserved after E2E teardown: {before}', flush=True)
    return status


def require_vm():
    # tart list / get leak kernel memory on macOS 27 with stopped ASIF disks, so look at the directory instead.
    home = Path(os.environ.get('TART_HOME') or Path.home() / '.tart')
    if not (home / 'vms' / VM).is_dir():
        raise SystemExit(VM_SETUP.format(home=home))


def pack(root, archive):
    products = root / 'clients/macos/.build/E2EDerivedData/Build/Products'
    xctestrun = max(products.glob('ReleashE2E_*.xctestrun'), key=lambda path: path.stat().st_mtime)
    build = root / 'clients/macos/.build'
    fixture = Path(json.loads((build / 'agent-tui-fixture.json').read_text())['executable'])
    # The daemon outside the app reads server/../workflows, so server/ has to exist in the VM too.
    paths = [xctestrun, products / 'Debug', build / 'Helpers/Debug', build / 'Helpers/Update',
             build / 'agent-tui-fixture.json', fixture, root / 'workflows', root / 'server/Cargo.toml']
    run(['tar', '--no-xattrs', '--exclude', '*.dSYM', '--exclude', '*.o', '--exclude', '*.swiftmodule',
         '-cf', str(archive), '-C', '/', *[str(path.relative_to('/')) for path in paths]], root)
    return xctestrun


def wait_for_vm(process):
    # The GUI login finishes after the guest agent starts answering.
    ready = ['tart', 'exec', VM, 'sh', '-c', f'launchctl print gui/$(id -u) >/dev/null && test -d "{VM_SHARE}"']
    deadline = time.monotonic() + 180
    while time.monotonic() < deadline:
        if process.poll() is not None:
            raise RuntimeError(f'VM {VM} exited during startup')
        try:
            if subprocess.run(ready, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=30).returncode == 0:
                return
        except subprocess.TimeoutExpired:
            pass
        time.sleep(1)
    raise RuntimeError(f'VM {VM} did not become ready within 180 seconds')


def vm_test(root, options, result):
    def guest(*command, **kwargs):
        return subprocess.run(['tart', 'exec', VM, *command], **kwargs)

    with tempfile.TemporaryDirectory(prefix='releash-e2e-vm-') as share:
        xctestrun = pack(root, Path(share) / 'products.tar')
        vm = subprocess.Popen(['tart', 'run', VM, '--no-graphics', '--no-audio', '--no-clipboard',
                               f'--dir=e2e:{share}'], cwd=root)
        try:
            wait_for_vm(vm)
            # Files are unpacked to the same absolute path as on this Mac because the test bundle embeds it.
            guest('sudo', 'sh', '-c', 'rm -rf "$1" /tmp/Tests.xcresult && tar -xf "$2" -C / && chown -R admin "$1"',
                  'sh', str(root), f'{VM_SHARE}/products.tar', check=True)
            status = guest('xcodebuild', 'test-without-building', '-xctestrun', str(xctestrun),
                           *options, '-resultBundlePath', '/tmp/Tests.xcresult').returncode
            collected = guest('tar', '-cf', f'{VM_SHARE}/result.tar', '-C', '/tmp', 'Tests.xcresult').returncode
            if collected != 0:
                print(f'Failed to collect Tests.xcresult from VM {VM}', file=sys.stderr, flush=True)
                return status or collected
            run(['tar', '-xf', f'{share}/result.tar', '-C', share], root)
            shutil.move(f'{share}/Tests.xcresult', result)
            return status
        finally:
            subprocess.run(['tart', 'stop', VM])
            vm.wait()


def execute(root, tests, result, host=False, require_production=False, retry=False):
    macos = root / 'clients/macos'
    run(['swift', 'run', '--package-path', 'BuildTools', 'xcodegen', 'generate'], macos)
    base = ['xcodebuild', '-project', 'Releash.xcodeproj', '-scheme', 'ReleashE2E',
            '-clonedSourcePackagesDirPath', '.build/SourcePackages']
    run([*base, '-resolvePackageDependencies', '-onlyUsePackageVersionsFromResolvedFile'], macos)
    build = [*base, '-configuration', 'Debug', '-derivedDataPath', '.build/E2EDerivedData',
             '-disableAutomaticPackageResolution', '-skipPackagePluginValidation', 'CODE_SIGNING_ALLOWED=YES']
    destination = ['-destination', 'platform=macOS']
    options = [*destination, '-parallel-testing-enabled', 'NO', '-test-timeouts-enabled', 'YES',
               '-default-test-execution-time-allowance', '60',
               '-maximum-test-execution-time-allowance', '300']
    if retry:
        options.extend(['-retry-tests-on-failure', '-test-iterations', '2',
                        '-test-repetition-relaunch-enabled', 'YES'])
    options.extend(f'-only-testing:{test}' for test in tests)
    if host:
        return monitored_test([*build, *options, '-resultBundlePath', str(result), 'test'], macos, require_production)
    if result.exists():
        raise SystemExit(f'Result bundle already exists: {result}')
    # The VM has no signing certificate, and the update tests sign again with the identity of the built app.
    run([*build, *destination, 'CODE_SIGN_IDENTITY=-', 'CODE_SIGN_STYLE=Manual', 'DEVELOPMENT_TEAM=',
         'build-for-testing'], macos)
    return vm_test(root, options, result)


def main(args):
    host = args.host or args.verify_production
    if not host:
        require_vm()
    # All checkouts share this lock because XCUITest needs the foreground application and there is one VM.
    with open(LOCK, 'a') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        if args.result_bundle:
            result = args.result_bundle.resolve()
            result.parent.mkdir(parents=True, exist_ok=True)
            return execute(ROOT, args.test, result, host, args.verify_production, args.retry)
        with tempfile.TemporaryDirectory(prefix='releash-e2e-result-') as directory:
            return execute(ROOT, args.test, Path(directory) / 'Tests.xcresult', host, args.verify_production, args.retry)


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('--result-bundle', type=Path, help='Preserve the xcresult at this path')
    parser.add_argument('--host', action='store_true', help='Run on this Mac instead of the VM; occupies the screen')
    parser.add_argument('--retry', action='store_true', help='Retry failed tests once')
    parser.add_argument('--build-fixture', action='store_true')
    parser.add_argument('--verify-production', action='store_true', help='Run on this Mac, require a running production app and server and verify they survive E2E')
    parser.add_argument('--test', action='append', default=[], help='Xcode target/class/method; omit for all regression tests')
    args = parser.parse_args()
    if args.build_fixture:
        build_fixture(ROOT)
        build_updated_cli(ROOT)
    else:
        raise SystemExit(main(args))
