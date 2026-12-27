"""Bundle a small press/release pair and its license for each switch. No CDN."""
import base64
import json
from pathlib import Path

root = Path(__file__).resolve().parents[1]
packs = root / 'Klickr/Sources/KlickrCore/Resources/SoundPacks'
items = []
for folder in sorted(packs.iterdir()):
    if not (folder / 'manifest.json').is_file():
        continue
    manifest = json.loads((folder / 'manifest.json').read_text())
    item = {key: manifest[key] for key in ('name', 'type', 'id')}
    item['license'] = (folder / 'LICENSE').read_text()
    for phase in ('press', 'release'):
        paths = manifest['sounds'].get(phase, {}).get('alpha', [])
        if paths:
            wav = (folder / paths[0]).read_bytes()
            item[phase] = base64.b64encode(wav).decode('ascii')
    items.append(item)

data = json.dumps(items, indent=1).replace('<', r'\u003c')
script = 'const packs = ' + data + ';\n'
(root / 'docs/packs.js').write_text(script)
source = (root / 'docs/index.html').read_text()
standalone = source.replace('<script src="packs.js"></script>', '<script>' + script + '</script>')
(root / 'dist').mkdir(exist_ok=True)
(root / 'dist/Klickr-preview.html').write_text(standalone)
