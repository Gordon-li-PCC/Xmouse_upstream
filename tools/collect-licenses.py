"""Regenerate committed Rust dependency license notices using Cargo's resolved graph.

Run: python tools/collect-licenses.py [--cargo path/to/cargo.exe] [--offline]
Only package metadata and license/notice texts are copied, never credentials or source caches.
"""
from pathlib import Path
import argparse
import hashlib
import json
import subprocess

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--cargo', default='cargo')
parser.add_argument('--offline', action='store_true')
args = parser.parse_args()
root = Path(__file__).resolve().parents[1]
command = [args.cargo, 'metadata', '--locked', '--format-version', '1', '--filter-platform', 'x86_64-pc-windows-msvc']
if args.offline:
    command.append('--offline')
graph = json.loads(subprocess.check_output(command, cwd=root))
output = root / 'licenses/rust'
output.mkdir(parents=True, exist_ok=True)
records = []
for package in sorted(graph['packages'], key=lambda p: (p['name'], p['version'])):
    if package['name'] == 'xstreampad':
        continue
    folder = Path(package['manifest_path']).parent
    names = {f for f in folder.rglob('*') if f.is_file() and (f.name.upper().startswith(('LICENSE', 'LICENCE', 'COPYING', 'NOTICE', 'AUTHORS', 'COPYRIGHT', 'PATENTS', 'OFL', 'UFL')) or 'license' in f.name.lower())}
    for subfolder in ('LICENSES', 'licenses'):
        if (folder / subfolder).is_dir():
            names.update(f for f in (folder / subfolder).rglob('*') if f.is_file())
    if package.get('license_file'):
        names.add(folder / package['license_file'])
    copied = []
    destination = output / f"{package['name']}-{package['version']}"
    for source in sorted(names):
        if not source.is_file():
            continue
        relative = source.relative_to(folder)
        target = destination / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(source.read_bytes())
        copied.append(str(target.relative_to(root)).replace('\\', '/'))
    supplemental = root / 'licenses/upstream/sources.json'
    if supplemental.is_file():
        extra = json.loads(supplemental.read_text(encoding='utf-8')).get(f"{package['name']}-{package['version']}", [])
        copied.extend(item['file'] for item in extra)
    records.append({'name': package['name'], 'version': package['version'], 'license': package.get('license'),
                    'repository': package.get('repository'), 'licenseFiles': copied})
report = {'target': 'x86_64-pc-windows-msvc',
          'cargoLockSha256': hashlib.sha256((root / 'Cargo.lock').read_bytes()).hexdigest(),
          'packages': records}
(root / 'licenses/dependencies.json').write_text(json.dumps(report, ensure_ascii=False, indent=2) + '\n', encoding='utf-8')
missing = [p['name'] + '-' + p['version'] for p in records if not p['licenseFiles']]
print(json.dumps({'packages': len(records), 'withoutBundledLicenseText': missing}))
