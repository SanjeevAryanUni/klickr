"""Exercise the Mac installer against a local, ad-hoc signed CI build."""
from pathlib import Path
import hashlib
import plistlib
import subprocess
import tempfile


def smoke_test(directory):
    root = Path(__file__).resolve().parents[1]
    app = root / 'Klickr.app'
    version = plistlib.loads((app / 'Contents/Info.plist').read_bytes())['CFBundleShortVersionString']
    archive = directory / 'Klickr-macOS-universal.zip'
    subprocess.run(['ditto', '-c', '-k', '--keepParent', app, archive], check=True)
    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    sums = directory / 'SHA256SUMS.txt'
    sums.write_text(f'{digest}  {archive.name}\n')

    # Redirect downloads and the install directory. Never interact with running apps.
    script = (root / 'install.sh').read_text()
    start = script.index('stop_macos_app() {')
    end = script.index('uninstall_macos() {', start)
    script = script[:start] + 'stop_macos_app() { :; }\n' + script[end:]
    script = script.replace('/Applications', '$TEST_DEST')
    script = script.replace('https://github.com/${REPO}/releases/download/${VERSION_TAG}', '$TEST_URL')
    if '/Applications' in script or 'pkill' in script or 'osascript' in script:
        raise RuntimeError('Unsafe installer test setup')
    path = directory / 'installer.sh'
    path.write_text(script)
    dest = directory / 'Test Applications'
    dest.mkdir()
    installed = dest / 'Klickr.app'

    def run(*args, expected=0):
        test_env = dict(PATH='/usr/bin:/bin:/usr/sbin:/sbin', TEST_DEST=str(dest),
                        TEST_URL=directory.as_uri(), TMPDIR=str(directory))
        result = subprocess.run(['/bin/bash', path, *args], env=test_env,
                                capture_output=True, text=True)
        if result.returncode != expected:
            raise RuntimeError(result.stderr or result.stdout)
        return result.stderr

    for args in [(), ('--version', version)]:
        if 'ad-hoc signed' not in run(*args):
            raise RuntimeError('Missing ad-hoc signing warning')
        subprocess.run(['codesign', '--verify', '--deep', '--strict', installed], check=True)
        if len(list(installed.rglob('manifest.json'))) != 14:
            raise RuntimeError('Missing packs after installation')

    sums.write_text(f'{"0" * 64}  {archive.name}\n')
    if 'checksum mismatch' not in run(expected=1):
        raise RuntimeError('Checksum mismatch not reported')
    subprocess.run(['codesign', '--verify', '--deep', '--strict', installed], check=True)
    run('--uninstall')
    if installed.exists():
        raise RuntimeError('Temporary installation survived uninstall')


if __name__ == '__main__':
    with tempfile.TemporaryDirectory(prefix='klickr-test-') as folder:
        smoke_test(Path(folder).resolve())
    print('Verified fresh install, signature warning, upgrade, checksum rejection and removal.')
