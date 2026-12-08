"""Real negative release cases; no app, accounts, media or model execution."""
import hashlib
import importlib.util
import json
from pathlib import Path
import tempfile
import unittest

spec = importlib.util.spec_from_file_location("release", Path(__file__).parents[1] / "scripts/verify_release.py")
release = importlib.util.module_from_spec(spec)
spec.loader.exec_module(release)


class ReleaseBoundary(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        (self.root / "LICENSES").mkdir()
        self.write("LICENSE", "Apache License")
        self.write("LICENSES/ORIGIN-MIT.txt", "MIT License")
        self.write("dependency-licenses.json", '{"unresolved": []}')
        self.write("source.rs", "fn main() {}")
        self.approve()

    def tearDown(self):
        self.tmp.cleanup()

    def write(self, name, content):
        (self.root / name).write_text(content)

    def approve(self):
        files = {str(p.relative_to(self.root)): hashlib.sha256(p.read_bytes()).hexdigest() for p in self.root.rglob("*") if p.is_file() and p.name != "PUBLIC_MANIFEST.json"}
        self.write("PUBLIC_MANIFEST.json", json.dumps({"files": files}))

    def test_valid_source_passes_and_unexpected_file_fails(self):
        self.assertEqual(release.verify(self.root), [])
        self.write("private-notes.md", "not approved")
        self.assertTrue(release.verify(self.root))

    def test_changed_approved_source_fails(self):
        self.write("source.rs", "changed")
        self.assertTrue(release.verify(self.root))

    def test_host_path_fails_even_when_manifest_approves_it(self):
        self.write("source.rs", "/" + "Users/fixture/private/file")
        self.approve()
        self.assertTrue(release.verify(self.root))

    def test_secret_artifact_fails_even_when_manifest_approves_it(self):
        self.write(".env", "fixture=true")
        self.approve()
        self.assertTrue(release.verify(self.root))

    def test_unresolved_license_is_not_success(self):
        self.write("dependency-licenses.json", '{"unresolved": ["example@1"]}')
        self.approve()
        self.assertTrue(release.verify(self.root))
