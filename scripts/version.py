#!/usr/bin/env python3
"""Check Lingram's version and changelog, or raise the version for a release.

Lingram has one version, `version` in `[workspace.package]` of Cargo.toml,
which every member crate inherits. It follows Semantic Versioning 2.0.0, and
`main` always carries the newest released version: only a release commit
changes it. CHANGELOG.md records what changed, newest first, under
`## Unreleased` until a release moves those entries into a section of its
own, `## X.Y.Z - YYYY-MM-DD`.

    python3 -I scripts/version.py check [--tag vX.Y.Z] [--notes FILE]

checks that:

* the version is MAJOR.MINOR.PATCH, optionally with a pre-release
  (`1.1.0-rc.1`), and without build metadata;
* every member crate inherits it (`version.workspace = true`), and Cargo.lock
  records it for every member;
* CHANGELOG.md starts with `## Unreleased`, its released sections are dated,
  unique and newest first, the newest is the version in Cargo.toml, and that
  section says something;
* the AppStream metadata's newest release
  (packaging/dev.lingram.Lingram.metainfo.xml), which software centres and
  the Flatpak show, is that version on that section's date.

With `--tag` the tag must be `v` followed by exactly the version: the release
archive is named from the tag, while the binary reports the version in
Settings and to Telegram's list of active sessions. With `--notes` the
version's changelog section is written to FILE as the release notes.

    python3 -I scripts/version.py bump X.Y.Z [--date YYYY-MM-DD]

raises the version for a release: it refuses a version that is not newer, or
an empty `## Unreleased`; moves the Unreleased entries into a section dated
today (or `--date`); adds the release to the AppStream metadata; sets the
version in Cargo.toml; lets Cargo update Cargo.lock; and runs the check. It
commits nothing.

    python3 -I scripts/version.py date [--date YYYY-MM-DD]

moves the newest release, which must be the workspace version, to today (or
`--date`) in CHANGELOG.md and the AppStream metadata, for a version raised
on one day and tagged on a later one. It refuses a date before the release
below it, and runs the check.

Only the Python standard library is used. Exit status 1 lists every problem.
"""

import argparse
import datetime
import re
import shutil
import subprocess
import sys
import tomllib
import xml.etree.ElementTree as ElementTree
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MANIFEST = ROOT / "Cargo.toml"
LOCKFILE = ROOT / "Cargo.lock"
CHANGELOG = ROOT / "CHANGELOG.md"
METAINFO = ROOT / "packaging" / "dev.lingram.Lingram.metainfo.xml"

# semver.org's grammar, without build metadata: a tag cannot tell two builds
# apart by it, and Cargo ignores it when comparing versions.
SEMVER = re.compile(
    r"(?P<major>0|[1-9]\d*)\.(?P<minor>0|[1-9]\d*)\.(?P<patch>0|[1-9]\d*)"
    r"(?:-(?P<pre>(?:0|[1-9]\d*|\d*[A-Za-z-][0-9A-Za-z-]*)"
    r"(?:\.(?:0|[1-9]\d*|\d*[A-Za-z-][0-9A-Za-z-]*))*))?"
)
UNRELEASED = "## Unreleased"
RELEASED = re.compile(r"^## (?P<version>\S+) - (?P<date>\d{4}-\d{2}-\d{2})$")
SECTION = re.compile(r"^## ", re.M)


def parse(version):
    """The version's precedence key, or None if it is not a SemVer version."""
    match = SEMVER.fullmatch(version)
    if not match:
        return None
    core = tuple(int(match[part]) for part in ("major", "minor", "patch"))
    if match["pre"] is None:
        # A release sorts after every pre-release of the same core.
        return core, (1,)
    fields = []
    for field in match["pre"].split("."):
        # Numeric identifiers sort before alphanumeric ones.
        fields.append((0, int(field), "") if field.isdigit() else (1, 0, field))
    return core, (0, *fields)


def workspace_version():
    manifest = tomllib.loads(MANIFEST.read_text(encoding="utf-8"))
    return manifest["workspace"]["package"]["version"], manifest["workspace"]["members"]


def sections(text):
    """The changelog's `## ` sections as (heading, body) pairs, in order."""
    starts = [m.start() for m in SECTION.finditer(text)]
    out = []
    for i, start in enumerate(starts):
        end = starts[i + 1] if i + 1 < len(starts) else len(text)
        heading, _, body = text[start:end].partition("\n")
        out.append((heading.rstrip(), body))
    return out


def has_entries(body):
    """Whether a section says anything beyond `###` sub-headings."""
    return any(line.strip() and not line.startswith("#") for line in body.splitlines())


def check(tag=None, notes=None):
    problems = []
    version, members = workspace_version()
    if parse(version) is None:
        problems.append(
            f"Cargo.toml: version {version!r} is not MAJOR.MINOR.PATCH with an "
            "optional pre-release (build metadata is not used)"
        )

    names = []
    for member in members:
        path = ROOT / member / "Cargo.toml"
        package = tomllib.loads(path.read_text(encoding="utf-8"))["package"]
        names.append(package["name"])
        if package.get("version") != {"workspace": True}:
            problems.append(
                f"{path.relative_to(ROOT)}: the version must be inherited "
                "with `version.workspace = true`"
            )

    locked = {
        package["name"]: package["version"]
        for package in tomllib.loads(LOCKFILE.read_text(encoding="utf-8"))["package"]
        if package["name"] in names
    }
    for name in names:
        if locked.get(name) != version:
            problems.append(
                f"Cargo.lock: {name} is at {locked.get(name)}, not {version}; "
                "any cargo command updates it"
            )

    if not CHANGELOG.exists():
        problems.append("CHANGELOG.md does not exist")
        return report(problems)
    found = sections(CHANGELOG.read_text(encoding="utf-8"))
    if not found or found[0][0] != UNRELEASED:
        problems.append(f"CHANGELOG.md: the first section must be `{UNRELEASED}`")
    released = []
    for heading, body in found[1:]:
        match = RELEASED.match(heading)
        if not match:
            problems.append(
                f"CHANGELOG.md: `{heading}` is not `## X.Y.Z - YYYY-MM-DD`"
                + (f", or a second `{UNRELEASED}`" if heading == UNRELEASED else "")
            )
            continue
        key = parse(match["version"])
        try:
            date = datetime.date.fromisoformat(match["date"])
        except ValueError:
            date = None
        if key is None:
            problems.append(f"CHANGELOG.md: `{heading}` does not name a SemVer version")
        if date is None:
            problems.append(f"CHANGELOG.md: `{heading}` does not name a real date")
        released.append((match["version"], key, date, body, heading))

    seen = set()
    for (_, key, date, _, heading), (_, older_key, older_date, _, older) in zip(
        released, released[1:]
    ):
        if key and older_key and key <= older_key:
            problems.append(f"CHANGELOG.md: `{heading}` must be newer than `{older}` below it")
        if date and older_date and date < older_date:
            problems.append(f"CHANGELOG.md: `{heading}` is dated before `{older}` below it")
    for name, *_ in released:
        if name in seen:
            problems.append(f"CHANGELOG.md: {name} has two sections")
        seen.add(name)

    current = next((r for r in released if r[0] == version), None)
    if not released or released[0][0] != version:
        problems.append(
            f"CHANGELOG.md: the newest released section must be {version}, the "
            "version in Cargo.toml; raise both with `scripts/version.py bump`"
        )
    if current and not has_entries(current[3]):
        problems.append(f"CHANGELOG.md: the {version} section lists no changes")

    problems.extend(metainfo_problems(version, current[2] if current else None))

    if tag is not None and tag != f"v{version}":
        problems.append(f"tag {tag} does not match the version {version}; expected v{version}")

    if not problems and notes is not None:
        Path(notes).write_text(current[3].strip("\n") + "\n", encoding="utf-8")

    if not problems:
        print(f"Lingram {version}: Cargo.toml, Cargo.lock, CHANGELOG.md and the metainfo agree"
              + (f", and so does the tag {tag}" if tag else ""))
    return report(problems)


def metainfo_problems(version, date):
    """What is wrong with the metainfo's releases for `version` of `date`."""
    name = METAINFO.relative_to(ROOT)
    try:
        releases = ElementTree.parse(METAINFO).getroot().findall("./releases/release")
    except (OSError, ElementTree.ParseError) as error:
        return [f"{name}: cannot be read: {error}"]
    if not releases:
        return [f"{name}: lists no releases"]
    newest = releases[0]
    problems = []
    if newest.get("version") != version:
        problems.append(
            f"{name}: the newest release is {newest.get('version')}, not {version}; "
            "`scripts/version.py bump` adds it"
        )
    elif date is not None and newest.get("date") != date.isoformat():
        problems.append(
            f"{name}: {version} is dated {newest.get('date')}, but CHANGELOG.md "
            f"dates it {date.isoformat()}"
        )
    return problems


def bump(new, date):
    problems = []
    old, _ = workspace_version()
    new_key, old_key = parse(new), parse(old)
    if new_key is None:
        problems.append(f"{new!r} is not MAJOR.MINOR.PATCH with an optional pre-release")
    elif old_key is not None and new_key <= old_key:
        problems.append(f"{new} is not newer than the current version {old}")
    text = CHANGELOG.read_text(encoding="utf-8") if CHANGELOG.exists() else ""
    found = sections(text)
    if not found or found[0][0] != UNRELEASED:
        problems.append(f"CHANGELOG.md: the first section must be `{UNRELEASED}`")
    elif not has_entries(found[0][1]):
        problems.append("CHANGELOG.md: nothing is listed under Unreleased, so there is nothing to release")
    metainfo = METAINFO.read_text(encoding="utf-8")
    releases = re.search(r"^(?P<indent>[ \t]*)<releases>\n(?P<inner>[ \t]*)<release ", metainfo, re.M)
    if not releases:
        problems.append(f"{METAINFO.relative_to(ROOT)}: no <releases> list with a <release> to add to")
    if problems:
        return report(problems)

    # The metainfo first: it is the only file whose edit can still find
    # nothing to do, and a refusal then leaves all three as they were.
    entry = f'{releases["inner"]}<release version="{new}" date="{date.isoformat()}"/>\n'
    at = releases.start("inner")
    METAINFO.write_text(metainfo[:at] + entry + metainfo[at:], encoding="utf-8")

    start = text.index(UNRELEASED)
    after = start + len(UNRELEASED)
    CHANGELOG.write_text(
        text[:after] + f"\n\n## {new} - {date.isoformat()}" + text[after:], encoding="utf-8"
    )

    manifest = MANIFEST.read_text(encoding="utf-8")
    table = re.search(r"^\[workspace\.package\]\n(?:(?!\[).*\n)*", manifest, re.M)
    line = re.compile(r'^version = "[^"]*"$', re.M)
    if not table or len(line.findall(table[0])) != 1:
        return report(["Cargo.toml: no single `version = \"...\"` line in [workspace.package]"])
    body = line.sub(f'version = "{new}"', table[0])
    MANIFEST.write_text(manifest[: table.start()] + body + manifest[table.end():], encoding="utf-8")

    cargo = shutil.which("cargo")
    if cargo is None:
        return report(["cargo is not installed, so Cargo.lock was not updated"])
    # `cargo metadata` resolves the workspace and rewrites only the members'
    # entries: no dependency is updated and nothing is downloaded.
    subprocess.run(
        [cargo, "metadata", "--offline", "--format-version", "1"],
        cwd=ROOT, check=True, stdout=subprocess.DEVNULL,
    )
    print(f"Raised the version from {old} to {new}.")
    return check()


def redate(version, date, verify=True):
    """Moves the newest release, which must be `version`, to `date`: its
    CHANGELOG.md heading and its metainfo <release>. For a version that was
    raised but not yet tagged, released on another day than it was raised."""
    problems = []
    text = CHANGELOG.read_text(encoding="utf-8") if CHANGELOG.exists() else ""
    found = sections(text)
    newest = RELEASED.match(found[1][0]) if len(found) > 1 else None
    if newest is None or newest["version"] != version:
        problems.append(f"CHANGELOG.md: the newest released section is not {version}")
    older = RELEASED.match(found[2][0]) if len(found) > 2 else None
    if older and date.isoformat() < older["date"]:
        problems.append(
            f"{date.isoformat()} is before {older['version']}, released {older['date']}"
        )
    metainfo = METAINFO.read_text(encoding="utf-8")
    release = re.compile(rf'<release version="{re.escape(version)}" date="[^"]*"/>')
    first = re.search(r"<release ", metainfo)
    match = release.search(metainfo)
    if not match or not first or match.start() != first.start():
        problems.append(f"{METAINFO.name}: the newest release is not {version}")
    if problems:
        return report(problems)

    old_heading = found[1][0]
    new_heading = f"## {version} - {date.isoformat()}"
    at = text.index(old_heading)
    CHANGELOG.write_text(text[:at] + new_heading + text[at + len(old_heading):], encoding="utf-8")
    METAINFO.write_text(
        metainfo[: match.start()]
        + f'<release version="{version}" date="{date.isoformat()}"/>'
        + metainfo[match.end():],
        encoding="utf-8",
    )
    print(f"Dated {version} {date.isoformat()}.")
    return check() if verify else 0


def report(problems):
    for problem in problems:
        print(problem, file=sys.stderr)
    return 1 if problems else 0


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    commands = parser.add_subparsers(dest="command", required=True)
    checking = commands.add_parser("check", help="check the version and the changelog")
    checking.add_argument("--tag", help="a release tag that must match the version")
    checking.add_argument("--notes", help="write the version's changelog section here")
    raising = commands.add_parser("bump", help="raise the version for a release")
    raising.add_argument("version", help="the new version, without a leading v")
    raising.add_argument(
        "--date", type=datetime.date.fromisoformat, default=datetime.date.today(),
        help="the release date (default: today)",
    )
    dating = commands.add_parser(
        "date", help="move the newest release, not yet tagged, to another day"
    )
    dating.add_argument(
        "--date", type=datetime.date.fromisoformat, default=datetime.date.today(),
        help="the release date (default: today)",
    )
    args = parser.parse_args()
    if args.command == "check":
        return check(args.tag, args.notes)
    if args.command == "date":
        return redate(workspace_version()[0], args.date)
    return bump(args.version, args.date)


if __name__ == "__main__":
    sys.exit(main())
