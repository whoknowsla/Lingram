#!/usr/bin/env python3
"""Says whether a version is to become the newest release that users get.

    python3 -I scripts/release-latest.py VERSION [TAG...]

prints `true` when VERSION has no pre-release part and is at least as new
as every released version among the TAGs (`vX.Y.Z`; pre-releases and other
tags are ignored), and `false` otherwise. The release workflow asks it with
the repository's existing release tags: only a `true` version is marked
GitHub's latest release, which the install script downloads, and replaces
the Flatpak repository, so a patch to an older line, a pre-release or a
re-run of an old tag never moves users backwards.

Only the Python standard library is used.
"""

import importlib.util
import sys
from pathlib import Path

_spec = importlib.util.spec_from_file_location("version", Path(__file__).with_name("version.py"))
_version = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(_version)


def is_latest(version, tags):
    key = _version.parse(version)
    if key is None or key[1] != (1,):
        return False
    for tag in tags:
        other = _version.parse(tag[1:]) if tag.startswith("v") else None
        if other is not None and other[1] == (1,) and other > key:
            return False
    return True


def main():
    if len(sys.argv) < 2:
        print(__doc__.split("\n\n")[1].strip(), file=sys.stderr)
        return 2
    print("true" if is_latest(sys.argv[1], sys.argv[2:]) else "false")
    return 0


if __name__ == "__main__":
    sys.exit(main())
