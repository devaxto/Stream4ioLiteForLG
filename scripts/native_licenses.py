"""Bundle the exact dependency notices from the locked Cargo dependency graph."""
import json
import subprocess
import sys
from pathlib import Path
root = Path(__file__).resolve().parents[1]
packages = {}
for crate in ['native', 'torrent']:
    metadata = json.loads(subprocess.check_output([
        'cargo', 'metadata', '--locked', '--offline', '--format-version', '1',
        '--filter-platform', 'armv7-unknown-linux-musleabihf',
        '--manifest-path', str(root / crate / 'Cargo.toml')], cwd=root / crate))
    resolved = {node['id'] for node in metadata['resolve']['nodes']}
    packages.update((package['id'], package) for package in metadata['packages']
                    if package['id'] in resolved and package['source'])
destination = Path(sys.argv[1])
destination.mkdir(parents=True, exist_ok=True)
for notice in (root / 'native/licenses').iterdir():
    if notice.is_file():
        (destination / notice.name).write_bytes(notice.read_bytes())
notices = []
for package in packages.values():
    source = Path(package['manifest_path']).parent
    notices.append({'name': package['name'], 'version': package['version'], 'license': package['license']})
    files = [p for p in source.iterdir() if p.is_file() and p.name.upper().startswith(('LICENSE', 'COPYING', 'UNLICENSE'))]
    if package['name'] == 'openssl-src':
        upstream_notice = source / 'openssl/LICENSE.txt'
        (destination / 'OpenSSL-LICENSE.txt').write_bytes(upstream_notice.read_bytes())
    if files:
        for file in files:
            (destination / f"{package['name']}-{package['version']}-{file.name}").write_bytes(file.read_bytes())
        continue
    bundled = root / 'torrent/licenses'
    if package['name'] == 'librqbit' or package['name'].startswith('librqbit-'):
        license_path = bundled / 'rqbit-LICENSE'
    else:
        matches = list(bundled.glob(f"{package['name']}-{package['version']}-LICENSE*"))
        if len(matches) != 1:
            raise SystemExit('Missing license: ' + package['name'])
        license_path = matches[0]
    (destination / license_path.name).write_bytes(license_path.read_bytes())
(destination / 'dependencies.json').write_text(json.dumps(notices, indent=2) + '\n')
# The static executable also incorporates the Rust standard library and musl.
sysroot = Path(subprocess.check_output(['rustc', '--print', 'sysroot'], text=True, cwd=root / 'native').strip())
for name in ['COPYRIGHT', 'LICENSE-APACHE', 'LICENSE-MIT']:
    file = sysroot / 'share/doc/rust' / name
    if not file.is_file():
        raise SystemExit('Missing Rust distribution notice: ' + name)
    (destination / ('rust-' + name)).write_bytes(file.read_bytes())
