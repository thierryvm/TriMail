#!/usr/bin/env python3
"""Generate THIRD-PARTY-NOTICES.md from Cargo.lock (via cargo metadata) and the npm lockfile.

Usage (from the repository root): python3 scripts/third_party_notices.py > THIRD-PARTY-NOTICES.md
"""
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OWN = {"trimail-cli", "trimail-core", "trimail-desktop"}


def cargo_packages():
    out = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked"],
        cwd=ROOT, check=True, capture_output=True, text=True,
    ).stdout
    seen = {}
    for p in json.loads(out)["packages"]:
        if p["name"] in OWN:
            continue
        key = (p["name"], p["version"])
        seen[key] = (p.get("license") or "voir le dépôt", p.get("repository") or "")
    return sorted(seen.items())


def npm_packages():
    lock = json.loads((ROOT / "apps/desktop/package-lock.json").read_text(encoding="utf-8"))
    seen = {}
    for path, p in lock.get("packages", {}).items():
        if not path or p.get("dev") or p.get("devOptional"):
            continue
        name = path.split("node_modules/")[-1]
        seen[(name, p.get("version", ""))] = (p.get("license") or "voir le dépôt", "")
    return sorted(seen.items())


def table(rows):
    lines = ["| Bibliothèque | Version | Licence |", "|---|---|---|"]
    for (name, version), (lic, repo) in rows:
        label = f"[{name}]({repo})" if repo.startswith("https://") else name
        lines.append(f"| {label} | {version} | {lic} |")
    return "\n".join(lines)


def main():
    cargo = cargo_packages()
    npm = npm_packages()
    print("# Composants tiers de TriMail\n")
    print("TriMail est un logiciel propriétaire (voir [LICENSE](LICENSE)). Il s'appuie sur les")
    print("bibliothèques libres ci-dessous, qui restent sous leur propre licence. Les textes complets")
    print("des licences sont sur <https://spdx.org/licenses/> et dans le dépôt de chaque bibliothèque.")
    print("Fichier généré par `scripts/third_party_notices.py` : ne pas l'éditer à la main.\n")
    print(f"## Rust ({len(cargo)} crates, d'après Cargo.lock)\n")
    print(table(cargo))
    print(f"\n## Interface (npm, {len(npm)} paquets de production)\n")
    print(table(npm))


if __name__ == "__main__":
    sys.exit(main())
