"""Verify the explicit public source manifest and reject accidental private artifacts."""
from pathlib import Path
import argparse
import hashlib
import json
import re
import sys


def verify(root: Path) -> list[str]:
    manifest = json.loads((root / "PUBLIC_MANIFEST.json").read_text())
    expected = manifest["files"]
    actual = {
        str(p.relative_to(root)): p for p in root.rglob("*")
        if p.is_file() and not any(part in {".git", "target", "__pycache__"} for part in p.relative_to(root).parts)
    }
    errors = []
    if set(actual) != set(expected) | {"PUBLIC_MANIFEST.json"}:
        errors.append("Unexpected or missing public files")
    patterns = [
        re.compile(r"/" + r"Users/[^/\s]+/"),
        re.compile(r"/" + r"home/[^/\s]+/"),
        re.compile(r"gh" + r"p_[A-Za-z0-9]{30,}"),
        re.compile(r"AK" + r"IA[A-Z0-9]{16}"),
        re.compile(r"-----BEGIN " + r"(?:RSA |EC |OPENSSH )?PRIVATE KEY-----"),
    ]
    for rel, p in actual.items():
        if p.is_symlink() or p.stat().st_size > 1_000_000:
            errors.append(f"Unsafe artifact: {rel}")
            continue
        if p.name.startswith(".env") or p.suffix in {".pem", ".key", ".mp4", ".safetensors", ".sqlite"}:
            errors.append(f"Excluded artifact: {rel}")
        content = p.read_bytes()
        if rel in expected and hashlib.sha256(content).hexdigest() != expected[rel]:
            errors.append(f"Content differs from reviewed manifest: {rel}")
        try:
            text = content.decode("utf-8")
        except UnicodeDecodeError:
            errors.append(f"Unexpected binary: {rel}")
            continue
        if any(pattern.search(text) for pattern in patterns):
            errors.append(f"Potential private host path or credential: {rel}")
    licenses = json.loads((root / "dependency-licenses.json").read_text())
    if licenses.get("unresolved"):
        errors.append("Unresolved dependency license metadata")
    if "Apache License" not in (root / "LICENSE").read_text():
        errors.append("Missing Apache-2.0 license")
    if "MIT License" not in (root / "LICENSES/ORIGIN-MIT.txt").read_text():
        errors.append("Missing original MIT notice")
    return errors


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[1])
    args = parser.parse_args()
    errors = verify(args.root)
    if errors:
        print("\n".join(errors), file=sys.stderr)
        return 1
    print("PASS: explicit public file hashes, source-only artifacts, private-data patterns and declared licenses")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
