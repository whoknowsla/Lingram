"""Tests for the release scripts written in Python: scripts/version.py's
version order and its `check`, `bump` and `date` commands, and
scripts/release-latest.py.

    python3 -I -m unittest discover -s scripts -p 'test_*.py'

Only the standard library is used. The checks workflow runs it.
"""

import contextlib
import importlib.util
import io
import shutil
import tempfile
import unittest
from datetime import date
from pathlib import Path
from unittest import mock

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


class Precedence(unittest.TestCase):
    """SemVer 2.0.0's order, which decides whether a bump is newer."""

    def test_versions_sort_as_semver_orders_them(self):
        # semver.org's own example, then numbers compared as numbers.
        ordered = [
            "1.0.0-alpha", "1.0.0-alpha.1", "1.0.0-alpha.beta", "1.0.0-beta",
            "1.0.0-beta.2", "1.0.0-beta.11", "1.0.0-rc.1", "1.0.0", "1.0.1",
            "1.1.0-rc.2", "1.1.0-rc.10", "1.1.0", "2.0.0",
        ]
        keys = [version.parse(text) for text in ordered]
        self.assertNotIn(None, keys)
        self.assertEqual(keys, sorted(keys))
        self.assertEqual(len(set(keys)), len(keys))

    def test_what_is_not_a_release_version_is_refused(self):
        for text in ["1.0", "01.0.0", "1.0.0+build.5", "v1.0.0", "1.0.0-", "1.0.0-01"]:
            with self.subTest(text=text):
                self.assertIsNone(version.parse(text))


class Tree(unittest.TestCase):
    """A workspace of one member at 1.0.0, in agreement everywhere."""

    def setUp(self):
        self.root = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.root)
        self.saved = {
            name: getattr(version, name)
            for name in ("CHANGELOG", "METAINFO", "MANIFEST", "LOCKFILE", "ROOT")
        }
        self.addCleanup(lambda: [setattr(version, k, v) for k, v in self.saved.items()])
        version.ROOT = self.root
        version.MANIFEST = self.root / "Cargo.toml"
        version.LOCKFILE = self.root / "Cargo.lock"
        version.CHANGELOG = self.root / "CHANGELOG.md"
        version.METAINFO = self.root / "metainfo.xml"
        (self.root / "member").mkdir()
        self.write("Cargo.toml", '[workspace]\nmembers = ["member"]\n\n'
                   '[workspace.package]\nversion = "1.0.0"\nedition = "2021"\n')
        self.write("member/Cargo.toml", '[package]\nname = "member"\nversion.workspace = true\n')
        self.write("Cargo.lock", 'version = 4\n\n[[package]]\nname = "member"\nversion = "1.0.0"\n')
        self.write("CHANGELOG.md", "# Changelog\n\n## Unreleased\n\n- Next.\n\n"
                   "## 1.0.0 - 2026-10-01\n\n- First.\n")
        self.write("metainfo.xml", '<component>\n  <releases>\n'
                   '    <release version="1.0.0" date="2026-10-01"/>\n  </releases>\n</component>\n')

    def write(self, name, text):
        (self.root / name).write_text(text, encoding="utf-8")

    def read(self, name):
        return (self.root / name).read_text(encoding="utf-8")

    def edit(self, name, old, new):
        text = self.read(name)
        self.assertIn(old, text)
        self.write(name, text.replace(old, new, 1))

    def outcome(self, run):
        """The status and what was printed to standard error."""
        errors = io.StringIO()
        with contextlib.redirect_stderr(errors), contextlib.redirect_stdout(io.StringIO()):
            status = run()
        return status, errors.getvalue()


class Checking(Tree):
    """`version.py check` refuses every disagreement, one by one."""

    def test_a_tree_in_agreement_passes_and_writes_the_notes(self):
        notes = self.root / "notes.md"
        self.assertEqual(self.outcome(lambda: version.check("v1.0.0", notes))[0], 0)
        self.assertEqual(notes.read_text(encoding="utf-8"), "- First.\n")

    def test_each_disagreement_is_refused(self):
        cases = [
            ("member/Cargo.toml", "version.workspace = true", 'version = "1.0.0"', "inherited"),
            ("Cargo.lock", 'version = "1.0.0"', 'version = "0.9.0"', "Cargo.lock: member"),
            ("CHANGELOG.md", "## Unreleased\n\n- Next.\n\n", "", "first section"),
            ("CHANGELOG.md", "## 1.0.0 - 2026-10-01", "## 0.9.0 - 2026-10-01", "newest released"),
            ("CHANGELOG.md", "- First.\n", "### Added\n", "lists no changes"),
            ("CHANGELOG.md", "2026-10-01", "2026-02-30", "real date"),
            ("metainfo.xml", 'version="1.0.0"', 'version="0.9.0"', "newest release is 0.9.0"),
            ("metainfo.xml", 'date="2026-10-01"', 'date="2026-10-02"', "dated 2026-10-02"),
            ("Cargo.toml", 'version = "1.0.0"', 'version = "1.0.0+5"', "not MAJOR.MINOR.PATCH"),
        ]
        for name, old, new, problem in cases:
            with self.subTest(file=name, problem=problem):
                before = self.read(name)
                self.edit(name, old, new)
                status, errors = self.outcome(version.check)
                self.write(name, before)
                self.assertEqual(status, 1)
                self.assertIn(problem, errors)

    def test_released_sections_must_be_newest_first_and_once_each(self):
        self.edit("CHANGELOG.md", "- First.\n",
                  "- First.\n\n## 1.0.0 - 2026-09-01\n\n- Again.\n\n## 1.1.0 - 2026-08-01\n\n- Odd.\n")
        status, errors = self.outcome(version.check)
        self.assertEqual(status, 1)
        self.assertIn("1.0.0 has two sections", errors)
        self.assertIn("must be newer than `## 1.1.0", errors)

    def test_a_tag_must_name_exactly_the_version(self):
        for tag in ["1.0.0", "v1.0.1", "v1.0.0-rc.1"]:
            with self.subTest(tag=tag):
                status, errors = self.outcome(lambda: version.check(tag))
                self.assertEqual(status, 1)
                self.assertIn("does not match the version 1.0.0", errors)


class Bumping(Tree):
    """`version.py bump` raises the version in every file, or in none.
    Cargo is kept out of reach, so it stops before rewriting Cargo.lock."""

    def setUp(self):
        super().setUp()
        cargo = mock.patch.object(version.shutil, "which", return_value=None)
        cargo.start()
        self.addCleanup(cargo.stop)

    def test_a_newer_version_moves_the_unreleased_entries_into_its_section(self):
        status, errors = self.outcome(lambda: version.bump("1.1.0", date(2026, 12, 21)))
        self.assertEqual(status, 1)
        self.assertIn("cargo is not installed", errors)
        self.assertIn(
            "## Unreleased\n\n## 1.1.0 - 2026-12-21\n\n- Next.\n\n## 1.0.0 - 2026-10-01",
            self.read("CHANGELOG.md"),
        )
        self.assertIn(
            '<releases>\n    <release version="1.1.0" date="2026-12-21"/>\n'
            '    <release version="1.0.0" date="2026-10-01"/>',
            self.read("metainfo.xml"),
        )
        self.assertIn('[workspace.package]\nversion = "1.1.0"\n', self.read("Cargo.toml"))

    def test_a_refused_bump_changes_nothing(self):
        cases = [
            ("1.0.0", None, "not newer"),
            ("1.0.0-rc.1", None, "not newer"),
            ("1.1", None, "not MAJOR.MINOR.PATCH"),
            ("1.1.0", ("CHANGELOG.md", "- Next.\n", ""), "nothing is listed under Unreleased"),
            ("1.1.0", ("metainfo.xml", "<releases>", "<history>"), "no <releases> list"),
        ]
        names = ("Cargo.toml", "CHANGELOG.md", "metainfo.xml")
        original = {name: self.read(name) for name in names}
        for new, change, problem in cases:
            with self.subTest(version=new, problem=problem):
                if change:
                    self.edit(*change)
                before = {name: self.read(name) for name in names}
                status, errors = self.outcome(lambda: version.bump(new, date(2026, 12, 21)))
                after = {name: self.read(name) for name in names}
                for name, text in original.items():
                    self.write(name, text)
                self.assertEqual(status, 1)
                self.assertIn(problem, errors)
                self.assertEqual(after, before)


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
