"""Tests for the release scripts written in Python: scripts/version.py's
`date` command and scripts/release-latest.py.

    python3 -I -m unittest discover -s scripts -p 'test_*.py'

Only the standard library is used. The checks workflow runs it.
"""

import importlib.util
import shutil
import tempfile
import unittest
from datetime import date
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent


def load(name, file):
    spec = importlib.util.spec_from_file_location(name, SCRIPTS / file)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


version = load("version", "version.py")
release_latest = load("release_latest", "release-latest.py")


class Dating(unittest.TestCase):
    """`version.py date` moves the newest release to another day."""

    def setUp(self):
        self.directory = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.directory)
        self.saved = {
            name: getattr(version, name)
            for name in ("CHANGELOG", "METAINFO", "MANIFEST", "LOCKFILE", "ROOT")
        }
        self.addCleanup(lambda: [setattr(version, k, v) for k, v in self.saved.items()])
        version.CHANGELOG = self.directory / "CHANGELOG.md"
        version.METAINFO = self.directory / "metainfo.xml"
        version.CHANGELOG.write_text(
            "# Changelog\n\n## Unreleased\n\n## 1.1.0 - 2026-11-23\n\n- New.\n\n"
            "## 1.0.0 - 2026-10-01\n\n- First.\n",
            encoding="utf-8",
        )
        version.METAINFO.write_text(
            '<component>\n  <releases>\n    <release version="1.1.0" date="2026-11-23"/>\n'
            '    <release version="1.0.0" date="2026-10-01"/>\n  </releases>\n</component>\n',
            encoding="utf-8",
        )

    def test_date_moves_the_newest_section_and_the_metainfo_release(self):
        status = version.redate("1.1.0", date(2026, 12, 20), verify=False)
        self.assertEqual(status, 0)
        text = version.CHANGELOG.read_text(encoding="utf-8")
        self.assertIn("## 1.1.0 - 2026-12-20\n", text)
        self.assertIn("## 1.0.0 - 2026-10-01\n", text)
        metainfo = version.METAINFO.read_text(encoding="utf-8")
        self.assertIn('<release version="1.1.0" date="2026-12-20"/>', metainfo)
        self.assertIn('<release version="1.0.0" date="2026-10-01"/>', metainfo)

    def test_date_refuses_when_the_newest_section_is_not_the_version(self):
        status = version.redate("1.2.0", date(2026, 12, 20), verify=False)
        self.assertEqual(status, 1)
        self.assertIn("## 1.1.0 - 2026-11-23\n", version.CHANGELOG.read_text(encoding="utf-8"))

    def test_date_refuses_a_date_before_the_previous_release(self):
        status = version.redate("1.1.0", date(2026, 9, 1), verify=False)
        self.assertEqual(status, 1)
        self.assertIn("## 1.1.0 - 2026-11-23\n", version.CHANGELOG.read_text(encoding="utf-8"))


class Latest(unittest.TestCase):
    """Whether a version may become the one /releases/latest and the Flatpak
    repository offer."""

    def test_a_patch_to_an_older_line_is_not_the_latest(self):
        self.assertFalse(release_latest.is_latest("1.0.1", ["v1.0.0", "v1.1.0"]))

    def test_a_pre_release_is_never_the_latest(self):
        self.assertFalse(release_latest.is_latest("1.2.0-rc.1", ["v1.1.0"]))

    def test_the_highest_release_is_the_latest(self):
        self.assertTrue(release_latest.is_latest("1.2.0", ["v1.1.0", "v1.0.0"]))

    def test_a_rerun_of_the_newest_release_is_the_latest(self):
        self.assertTrue(release_latest.is_latest("1.2.0", ["v1.2.0", "v1.1.0"]))

    def test_the_first_release_is_the_latest(self):
        self.assertTrue(release_latest.is_latest("1.0.0", []))

    def test_pre_releases_and_other_tags_are_not_compared(self):
        self.assertTrue(release_latest.is_latest("1.1.0", ["v1.2.0-rc.1", "nightly", "v1.0.0"]))


if __name__ == "__main__":
    unittest.main()
