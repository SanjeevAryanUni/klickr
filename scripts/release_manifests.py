"""Build package-manager submissions from verified stable release archives."""
import argparse
import hashlib
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[1] / "packaging"


def render(version, assets, destination):
    if not re.fullmatch(r"\d+\.\d+\.\d+", version):
        raise ValueError("only stable versions can update package managers")
    checksums = {}
    for line in (assets / "SHA256SUMS.txt").read_text().splitlines():
        digest, name = line.split()
        if name in checksums:
            raise ValueError(f"duplicate checksum for {name}")
        checksums[name] = digest

    def verify(name):
        digest = hashlib.sha256((assets / name).read_bytes()).hexdigest()
        if checksums.get(name) != digest:
            raise ValueError(f"missing or incorrect checksum for {name}")
        return digest

    mac = verify("Klickr-macOS-universal.zip")
    win = verify("Klickr-Windows-x64.zip").upper()
    linux = {arch: verify(f"klickr-linux-{arch}.tar.gz") for arch in ("x86_64", "aarch64")}

    def replace(pattern, value, text):
        updated, count = re.subn(pattern, lambda m: m[1] + value, text, flags=re.M)
        if count != 1:
            raise ValueError(f"expected exactly one match for {pattern}")
        return updated

    for filename in ["homebrew/klickr.rb", "aur/PKGBUILD", "aur/.SRCINFO",
                     "winget/SanjeevAryanUni.Klickr.yaml",
                     "winget/SanjeevAryanUni.Klickr.installer.yaml",
                     "winget/SanjeevAryanUni.Klickr.locale.en-US.yaml"]:
        text = (ROOT / filename).read_text()
        if filename.endswith(".rb"):
            text = replace(r'^(  version ")\d+\.\d+\.\d+', version, text)
            text = replace(r'^(  sha256 ")[a-f0-9]{64}', mac, text)
        elif filename.startswith("aur"):
            old = re.search(r"^\s*pkgver\s*=\s*(\d+\.\d+\.\d+)", text, re.M)[1]
            text = text.replace(old, version)
            for arch, digest in linux.items():
                text = replace(rf"^(\s*sha256sums_{arch}\s*=\s*(?:\(')?)[a-f0-9]{{64}}", digest, text)
        else:
            text = replace(r"^(PackageVersion: )\d+\.\d+\.\d+", version, text)
            if filename.endswith(".installer.yaml"):
                text = replace(r"^(    InstallerUrl: .*/download/v)\d+\.\d+\.\d+", version, text)
                text = replace(r"^(    InstallerSha256: )[A-Fa-f0-9]{64}", win, text)
        target = destination / filename
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(text)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("version")
    parser.add_argument("assets", type=Path)
    parser.add_argument("destination", type=Path)
    args = parser.parse_args()
    render(args.version, args.assets, args.destination)
