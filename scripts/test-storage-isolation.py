#!/usr/bin/env python3
"""Check only temporary local fixtures. No Core, database or real files."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from uuid import uuid4


@unittest.skipUnless(hasattr(os, "O_NOFOLLOW") and os.open in os.supports_dir_fd,
                     "requires Linux directory descriptors")
class StorageIsolation(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.base = Path(temp.name)
        self.a, self.b, self.f, self.g = [str(uuid4()) for _ in range(4)]
        self.blob = b"test"
        self.digest = hashlib.sha256(self.blob).hexdigest()
        self.rows = [f"{i}\t{f}\t4\t{self.digest}\n" for i, f in
                     [(self.a, self.f), (self.b, self.g)]]
        self.first = self.path(self.a, self.f)
        self.second = self.path(self.b, self.g, legacy=True)
        for path in [self.first, self.second]:
            path.write_bytes(self.blob)

    def path(self, installation, file, legacy=False):
        folder = self.base / ".files" / installation
        if not legacy:
            folder /= file[:2]
        folder.mkdir(parents=True, exist_ok=True)
        return folder / (file + ".blob")

    def audit(self, verdict="FAIL", *, rows=None, verify=True):
        cmd = [sys.executable, str(Path(__file__).with_name("check-storage-isolation.py")),
               "--artifacts", str(self.base)]
        if verify:
            cmd.append("--verify-bytes")
        result = subprocess.run(cmd, input="".join(self.rows if rows is None else rows),
                                capture_output=True, text=True, timeout=10, check=False)
        self.assertEqual(result.stderr, "")
        for private in [str(self.base), self.a, self.b, self.f, self.g, self.digest]:
            self.assertNotIn(private, result.stdout)
        summary = json.loads(result.stdout)
        self.assertEqual(summary["verdict"], verdict)
        self.assertEqual(result.returncode, {"PASS": 0, "FAIL": 1, "NOT_RUN": 2}[verdict])
        return summary

    def test_mixed_layout_with_identical_bytes_uses_distinct_inodes(self):
        result = self.audit("PASS")
        self.assertTrue(result["verifiedDigests"])
        self.assertEqual(result["inodes"], 2)
        self.assertEqual(result["crossInstallationChecks"], 2)

    def test_insufficient_sample(self):
        self.audit("NOT_RUN", rows=[])
        self.audit("NOT_RUN", rows=self.rows[:1])

    def test_missing_and_misplaced(self):
        self.first.rename(self.path(self.b, self.f))
        result = self.audit()
        self.assertEqual((result["missing"], result["misplaced"]), (1, 1))

    def test_duplicate_legacy_copy(self):
        self.path(self.a, self.f, legacy=True).write_bytes(self.blob)
        self.assertEqual(self.audit()["duplicates"], 1)

    def test_hard_link_to_another_installation(self):
        self.first.unlink()
        os.link(self.second, self.first)
        self.audit(verify=False)

    def test_symlink_to_another_installation(self):
        self.first.unlink()
        self.first.symlink_to(self.second)
        self.audit()

    def test_symlink_directory(self):
        old = self.first.parent
        detached = self.base / "detached"
        old.rename(detached)
        old.symlink_to(detached, target_is_directory=True)
        self.audit()

    def test_size_and_digest_have_separate_checks(self):
        self.first.write_bytes(b"edit")
        self.assertFalse(self.audit("PASS", verify=False)["verifiedDigests"])
        self.audit()
        self.first.write_bytes(b"other")
        self.audit(verify=False)

    def test_invalid_or_duplicate_input_is_rejected_without_identifiers(self):
        for extra in [self.rows[0], self.rows[0].replace(self.f, ".."),
                      self.rows[0].replace("\t4\t", "\t-1\t"),
                      self.rows[0].replace(self.digest, "bad"), "\n"]:
            with self.subTest(extra=extra):
                self.audit(rows=[*self.rows, extra])


if __name__ == "__main__":
    unittest.main()
