#!/usr/bin/env python3
"""Launch the deterministic Lingram fixture and assert its AT-SPI tree.

    check_atspi.py /path/to/lingram
    check_atspi.py --flatpak dev.lingram.Lingram

The second form runs the installed Flatpak instead of a binary, so the
release can check the tree Orca sees through Flatpak's accessibility bus.
"""

from __future__ import annotations

import os
import re
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi  # noqa: E402


WINDOW_NAME = "Lingram Accessibility Fixture"
# The fixture window's description once its start-up menu round trip is over
# (`FIXTURE_SETTLED`, atspi_fixture.rs).
SETTLED_DESCRIPTION = "Fixture settled"


def children(node):
    """The node's children that still exist.

    A transient GTK node can disappear while its parent updates, and asking
    for it then raises. Only that node is skipped — not the siblings after
    it, as when the failure ended the whole enumeration.
    """
    try:
        count = node.get_child_count()
    except Exception:
        return
    for index in range(count):
        try:
            child = node.get_child_at_index(index)
        except Exception:
            continue
        if child is not None:
            yield child


def text_contents(node) -> str:
    """The node's AT-SPI Text interface contents, or "" where it has none."""
    try:
        count = Atspi.Text.get_character_count(node)
        return Atspi.Text.get_text(node, 0, count) or ""
    except Exception:
        return ""


def status_text(node) -> str:
    """What a screen reader reads for a status: its name, or failing that its text.

    GTK 4.14 — Ubuntu 24.04's, and the oldest this project supports — marks
    GTK_ACCESSIBLE_ROLE_STATUS name-prohibited (gtkatcontext.c), so a status
    label there has no name and carries its live text through the Text
    interface alone. GTK 4.22 exposes the same text as the name. Reading only
    the name made this check impossible to pass on the CI runner.
    """
    return (node.get_name() or "") or text_contents(node)


def walk(root):
    pending = [root]
    # PyGObject hashes a wrapper by the address of its GObject, and a freed
    # object's address can go to the next accessible libatspi creates — a
    # node the walk would then skip, subtree and all, as already seen. So
    # every visited node is kept alive until the walk ends.
    seen = {}
    while pending:
        node = pending.pop()
        identity = hash(node)
        if identity in seen:
            continue
        seen[identity] = node
        yield node
        pending.extend(children(node))


def wait_for_display(timeout: float = 10.0) -> None:
    """Waits until the X server named by DISPLAY accepts connections.

    On the CI runner the first fixture once failed with "Failed to open
    display" while the second, a moment later under the same Xvfb, passed:
    the server was not yet listening when the first client came. Only a
    local display (`:N`) is waited for; anything else is left to GTK.
    """
    match = re.fullmatch(r":(\d+)(?:\.\d+)?", os.environ.get("DISPLAY", ""))
    if match is None:
        return
    path = f"/tmp/.X11-unix/X{match.group(1)}"
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as probe:
            try:
                probe.connect(path)
                return
            except OSError:
                pass
        time.sleep(0.1)


def find_fixture(fixture: subprocess.Popen, timeout: float = 15.0):
    """The fixture's window, once the fixture shows it on the bus.

    A fixture that exits first is reported at once, not after the timeout;
    the last AT-SPI error is reported with the timeout, since a bus that
    answers nothing looks the same as a window that never came.
    """
    deadline = time.monotonic() + timeout
    error = None
    while time.monotonic() < deadline:
        if fixture.poll() is not None:
            raise AssertionError(
                f"the fixture exited with status {fixture.returncode} "
                f"before its window {WINDOW_NAME!r} appeared"
            )
        desktop = Atspi.get_desktop(0)
        for node in walk(desktop):
            try:
                if (node.get_name() or "") == WINDOW_NAME:
                    return node
            except Exception as exc:
                # A node can vanish between being listed and being read.
                error = exc
        time.sleep(0.1)
    desktop = Atspi.get_desktop(0)
    visible = []
    for node in walk(desktop):
        try:
            name = node.get_name() or ""
            if name:
                visible.append((node.get_role_name(), name))
        except Exception:
            pass
    last_error = f"; last AT-SPI error: {error!r}" if error is not None else ""
    raise AssertionError(
        f"AT-SPI window {WINDOW_NAME!r} did not appear; visible nodes: {visible[:30]}"
        f"{last_error}"
    )


def settle(root, timeout: float = 10.0) -> None:
    """Waits for the fixture's start-up menu round trip to finish.

    The fixture opens and dismisses the navigation menu once after it starts
    (`atspi_fixture.rs`), so the menu's states exist to be checked, and says
    so in its window's description when the menu is shut. A walk that lands
    before then sees a button with no expandable state yet, or the popover's
    items as well, and passes or fails on timing alone. Settled means: the
    fixture said so, nothing is expanded, and two walks a moment apart agree.
    """
    deadline = time.monotonic() + timeout
    while (root.get_description() or "") != SETTLED_DESCRIPTION:
        if time.monotonic() >= deadline:
            raise AssertionError(
                "the fixture never finished its start-up menu round trip"
            )
        time.sleep(0.1)
    # The tree gets a wait of its own: the description can arrive just
    # before the first deadline, and a shared one would then fail without
    # a single walk.
    deadline = time.monotonic() + timeout
    previous = -1
    expanded = []
    while time.monotonic() < deadline:
        nodes = list(walk(root))
        expanded = [node for node in nodes if state(node, Atspi.StateType.EXPANDED)]
        if not expanded and len(nodes) == previous:
            return
        previous = len(nodes)
        time.sleep(0.25)
    # Checking a tree still in motion is what this function exists to
    # prevent; failing on it would blame whatever assertion came first.
    still_expanded = [f"{node.get_name()!r} ({node.get_role_name()})" for node in expanded]
    raise AssertionError(
        f"the fixture's AT-SPI tree did not settle within {timeout:.0f} s: "
        f"last walk {previous} nodes, still expanded: {still_expanded}"
    )


def state(node, value) -> bool:
    return node.get_state_set().contains(value)


def node_path(node) -> str:
    parts = []
    current = node
    for _ in range(8):
        try:
            role = current.get_role_name() or "unknown"
            name = current.get_name() or "<unnamed>"
            index = current.get_index_in_parent()
            parts.append(f"{role}[{index}]:{name}")
            current = current.get_parent()
            if current is None:
                break
        except Exception:
            break
    return " > ".join(reversed(parts))


def inside_named_composite_control(node) -> bool:
    """GTK may expose unnamed implementation panels inside one named control."""
    current = node.get_parent()
    for _ in range(8):
        if current is None:
            return False
        role = current.get_role_name() or ""
        name = current.get_name() or ""
        if role in ("combo box", "toggle button") and name.strip():
            return True
        current = current.get_parent()
    return False


def assert_language_independent(nodes) -> dict:
    """What holds in every interface language. Returns nodes by name."""
    if len(nodes) > 240:
        raise AssertionError(f"fixture tree is unbounded: {len(nodes)} nodes")

    by_name = {}
    for node in nodes:
        name = node.get_name() or ""
        by_name.setdefault(name, []).append(node)
        if (
            state(node, Atspi.StateType.FOCUSABLE)
            and not name.strip()
            and not inside_named_composite_control(node)
        ):
            named_descendants = [
                (descendant.get_role_name(), descendant.get_name())
                for descendant in walk(node)
                if (descendant.get_name() or "").strip()
            ][:8]
            raise AssertionError(
                f"focusable {node.get_role_name()!r} has no accessible name; "
                f"path: {node_path(node)}; named descendants: {named_descendants}"
            )

    # Orca turns *any* expandable object into "<name> collapsed" whenever the
    # expanded state is not true (generator.py, _generate_state_expanded), and
    # a GtkMenuButton's node is an ancestor of every entry in its popover — so
    # a stray expandable there is read out while the user is on "New Group".
    # Only a real combo box, whose whole job is to expand, may carry it.
    expandable = [
        node
        for node in nodes
        if state(node, Atspi.StateType.EXPANDABLE)
        and node.get_role_name() != "combo box"
    ]
    if expandable:
        offenders = [
            f"{node.get_name()!r} ({node.get_role_name()})" for node in expandable
        ]
        raise AssertionError(
            "these nodes are expandable but are not combo boxes, so a screen "
            f"reader appends \"collapsed\" to them: {offenders}"
        )
    return by_name


# Names the real builders give in English. In another language none of them
# may survive: each would be a control the screen reader still reads in
# English. (Names the fixture writes itself — its sample chats and
# history — are fixture data and stay English.)
BUILDER_NAMES = [
    "Navigation menu",
    "Shortcut categories",
    "Reset all shortcuts",
    "Message history shortcuts",
    "Settings categories",
    "Account. Your name, username, bio and phone number",
    "Appearance. Theme, time format, message text size, and where conversations open",
    "Language",
    "Time format",
    "Card number",
    "Security code",
    "Cardholder name",
    "Pause video",
    "Pause audio",
    "Video position",
    "Audio position",
    "Playback speed",
    "Open in your media player",
    "Unread messages",
]


def assert_translated(root, language: str) -> None:
    """The fixture in a language other than English: the same tree, named
    in that language."""
    nodes = list(walk(root))
    by_name = assert_language_independent(nodes)
    leftovers = [name for name in BUILDER_NAMES if name in by_name]
    if leftovers:
        raise AssertionError(f"still English in {language!r}: {leftovers}")
    if language == "tr":
        choosers = [
            node for node in by_name.get("Dil", []) if node.get_role_name() == "combo box"
        ]
        if len(choosers) != 1 or not any(
            (shown.get_name() or "") == "Türkçe" for shown in walk(choosers[0])
        ):
            raise AssertionError("the language chooser is not one combo box Dil showing Türkçe")
    print(
        f"AT-SPI checks passed in {language!r}: {len(nodes)} nodes, every focusable "
        "named, nothing left in English"
    )


def assert_tree(root) -> None:
    nodes = list(walk(root))
    by_name = assert_language_independent(nodes)

    required = [
        "Navigation menu",
        "Search chats",
        "Chat list",
        "Alice profile photo",
        "Alice, Online",
        "Search messages",
        "Message history",
        "Poll answers",
        "Vote",
        "Card number",
        "Expiry date, month slash year",
        "Security code",
        "Cardholder name",
        "Billing country code",
        "Billing postal code",
        "Pause video",
        "Video position",
        "Pause audio",
        "Audio position",
        "Playback speed",
        "Auto-delete messages",
        "Open in your media player",
        "Attach",
        "Emoji picker",
        "Message",
        "Shortcut categories",
        "Reset all shortcuts",
        "Message history shortcuts",
    ]
    missing = [name for name in required if name not in by_name]
    if missing:
        available = sorted(name for name in by_name if name)
        raise AssertionError(
            f"required accessible nodes are missing: {missing}; "
            f"available names: {available}"
        )
    if "Background account control" in by_name:
        raise AssertionError("the inactive account surface leaked into the AT-SPI tree")

    # Each complete row narration must be one node. A duplicate means a
    # decorative visual label leaked out of Presentation and Orca will repeat.
    # The two chat rows are named by the real narration (`chat_row_label`),
    # measured from a fixed local noon, so they read the same everywhere.
    # The rows the look decorates: avatars, icon tiles, badges, bubbles.
    decorated_rows = [
        "Alice, Online, 2 new messages, Hello from the accessibility fixture, at 11:50",
        "Group, Study Group, Marked unread, Notifications muted, From Grace: See you at six, at 11:50",
        "Alice, 10:15, This is a short message",
        "You, 10:16, A long message can be opened in the read-only message text dialog",
        "News Channel, 10:17, Release notes, Leave a comment",
        "Ada Byron, Online",
        "Grace, Last seen within a week",
        "Phone number. My contacts",
        "Last seen and online. Nobody",
        "Account. Your name, username, bio and phone number",
        "Appearance. Theme, time format, message text size, and where conversations open",
    ]
    # The shortcut rows carry no decoration, but are single nodes too.
    row_names = decorated_rows + [
        "General, 4 shortcuts",
        "Message history, 11 shortcuts",
        "Reply: R",
        "Copy text: Control C",
    ]
    counts = {name: len(by_name.get(name, [])) for name in row_names}
    # No node at all is a changed narration (the fixture's wording, or the
    # fixture itself), not a leak: say which it is.
    absent = [name for name, count in counts.items() if count == 0]
    if absent:
        raise AssertionError(
            f"no row is named {absent}; if a narration changed on purpose, update this list"
        )
    repeated = {name: count for name, count in counts.items() if count > 1}
    if repeated:
        raise AssertionError(f"row narrations are not single nodes: {repeated}")

    # The look added to rows is decoration inside a row that already carries
    # its whole narration. None of it may surface as a node under the row:
    # not a label repeating the text, not an image, not an empty panel for
    # Orca's flat review to land on.
    leaky = {}
    for name in decorated_rows:
        leaked = [child.get_role_name() for child in children(by_name[name][0])]
        if leaked:
            leaky[name] = leaked
    if leaky:
        raise AssertionError(f"decorative row content leaked into the tree: {leaky}")

    # A message whose file is downloading holds a real progress bar under
    # its row, and nothing else: the bubble is still decoration.
    downloading = by_name.get("Bob, Video, Downloading, 40 percent, 4.0 MB of 10.0 MB, 10:18", [])
    if len(downloading) != 1:
        raise AssertionError(f"the downloading message row is not one node: {len(downloading)}")
    row = downloading[0]
    under = [node for node in walk(row) if hash(node) != hash(row)]
    bars = [node for node in under if node.get_role_name() == "progress bar"]
    if len(bars) != 1 or bars[0].get_name() != "Download progress":
        raise AssertionError(
            f"the downloading message holds no named progress bar: {[b.get_name() for b in bars]}"
        )
    # Anything else under the row would be read a second time: the bubble's
    # text and pictures are already in the row's name.
    leaked = [
        node.get_role_name()
        for node in under
        if node.get_role_name() != "progress bar"
        and (node.get_name() or node.get_role_name() in ("label", "image", "text"))
    ]
    if leaked:
        raise AssertionError(f"the downloading message leaks more than its progress bar: {leaked}")
    # The value is what the screen reader reports as the download moves on.
    try:
        value = Atspi.Value.get_current_value(bars[0])
        maximum = Atspi.Value.get_maximum_value(bars[0])
    except Exception as error:
        raise AssertionError(f"the download progress bar has no value: {error}") from error
    if maximum <= 0 or abs(value / maximum - 0.4) > 0.01:
        raise AssertionError(f"the download progress bar reads {value} of {maximum}, not 40%")

    radios = [node for node in nodes if node.get_role_name() == "radio button"]
    if len(radios) != 2:
        raise AssertionError(f"expected 2 poll radio buttons, found {len(radios)}")
    checked = [node for node in radios if state(node, Atspi.StateType.CHECKED)]
    if len(checked) != 1 or not (checked[0].get_name() or "").startswith("Yes"):
        raise AssertionError("poll checked state does not match its selected answer")

    security_roles = [node.get_role_name() for node in by_name["Security code"]]
    if "password text" not in security_roles:
        raise AssertionError(
            "payment security code is not exposed as protected password text; "
            f"roles are {security_roles!r}"
        )
    statuses = [node for node in nodes if node.get_role_name() == "status bar"]
    if not any("valid card number" in status_text(node) for node in statuses):
        raise AssertionError("card validation problem is not exposed as a live status")

    # The field in the message box's place where a chat cannot be written in:
    # a text field named like the box, holding the reason, that Orca reads as
    # read only (`AXUtilitiesState.is_read_only`: the state itself, or a text
    # that is not editable). The fixture's writable box carries the same name.
    refusals = [
        node
        for node in by_name["Message"]
        if text_contents(node) == "Only admins can post in this channel"
    ]
    if len(refusals) != 1:
        raise AssertionError(
            f"the reason a chat cannot be written in is not one field: {len(refusals)}"
        )
    refusal = refusals[0]
    if refusal.get_role_name() not in ("text", "entry"):
        raise AssertionError(f"that reason is a {refusal.get_role_name()!r}, not a text field")
    if not state(refusal, Atspi.StateType.FOCUSABLE):
        raise AssertionError("the reason a chat cannot be written in is not a tab stop")
    if state(refusal, Atspi.StateType.EDITABLE):
        raise AssertionError("the reason a chat cannot be written in can be typed over")

    for name in ("Chat list", "Message history", "Poll answers", "Shortcut categories"):
        description = by_name[name][0].get_description() or ""
        if "Tab" not in description:
            raise AssertionError(f"{name} does not expose its one-tab-stop instruction")
    search_description = by_name["Search messages"][0].get_description() or ""
    if "Ctrl+F" not in search_description:
        raise AssertionError("message search does not expose Ctrl+F")
    emoji_description = by_name["Emoji picker"][0].get_description() or ""
    if (
        "Control Shift E" not in emoji_description
        or "Control Left" not in emoji_description
        or "Control Right" not in emoji_description
    ):
        raise AssertionError("emoji picker does not expose its category shortcuts")
    comments_description = by_name[
        "News Channel, 10:17, Release notes, Leave a comment"
    ][0].get_description() or ""
    if "Press C" not in comments_description or "Open comments" not in comments_description:
        raise AssertionError("channel post does not expose its comments keyboard action")
    for name in ("Video position", "Audio position"):
        description = by_name[name][0].get_description() or ""
        if "Left and Right" not in description or "Space" not in description:
            raise AssertionError(f"{name} does not expose playback shortcuts")
    for name in ("Pause video", "Pause audio"):
        description = by_name[name][0].get_description() or ""
        if "Space" not in description or "Escape" not in description:
            raise AssertionError(f"{name} does not expose player shortcuts")
    # By name: the Language chooser is a combo box too, so any combo box at
    # all would pass whatever role the speed control had.
    speed_controls = [
        node for node in by_name.get("Playback speed", []) if node.get_role_name() == "combo box"
    ]
    if not speed_controls:
        raise AssertionError("media playback speed is not exposed as a combo box")

    # Settings > Language: a real combo box named by its persistent label,
    # not by the language it happens to show, saying when a change applies.
    language = [
        node for node in by_name.get("Language", []) if node.get_role_name() == "combo box"
    ]
    if len(language) != 1:
        raise AssertionError("the language chooser is not one combo box named Language")
    if "restarts" not in (language[0].get_description() or ""):
        raise AssertionError("the language chooser does not say a change applies on restart")

    # Settings > Appearance > Time format: named by its label too, and until
    # one is chosen it shows that the system's clock is followed.
    time_format = [
        node for node in by_name.get("Time format", []) if node.get_role_name() == "combo box"
    ]
    if len(time_format) != 1 or not any(
        (shown.get_name() or "") == "Follow the system" for shown in walk(time_format[0])
    ):
        raise AssertionError(
            "the clock chooser is not one combo box named Time format showing Follow the system"
        )

    print(f"AT-SPI checks passed: {len(nodes)} nodes, all required names and states present")


def fixture_command(arguments: list[str], settings: dict[str, str]) -> list[str] | None:
    """The command that starts the fixture, or None for a usage error.

    A binary inherits `settings` through the environment. `flatpak run`
    passes on only what it is told with `--env`, so there they are spelled
    out.
    """
    if len(arguments) == 1 and not arguments[0].startswith("-"):
        binary = Path(arguments[0]).resolve()
        if not binary.is_file():
            raise FileNotFoundError(binary)
        return [str(binary)]
    if len(arguments) == 2 and arguments[0] == "--flatpak" and arguments[1]:
        return [
            "flatpak",
            "run",
            *(f"--env={name}={value}" for name, value in sorted(settings.items())),
            arguments[1],
        ]
    return None


def main() -> int:
    env = os.environ.copy()
    # Blank counts as unset: the fixture would take an empty value as no
    # choice and follow the system locale.
    language = env.get("LINGRAM_LANGUAGE", "").strip() or "en"
    settings = {
        "GTK_A11Y": "atspi",
        "LINGRAM_ATSPI_FIXTURE": "1",
        "LINGRAM_LANGUAGE": language,
    }
    command = fixture_command(sys.argv[1:], settings)
    if command is None:
        print(
            "usage: check_atspi.py /path/to/lingram\n"
            "       check_atspi.py --flatpak APP_ID",
            file=sys.stderr,
        )
        return 2
    flatpak_app = sys.argv[2] if command[0] == "flatpak" else None

    wait_for_display()
    env.update(settings)
    # A file, not a pipe: nothing reads a pipe until the fixture exits, and a
    # fixture that logs more than the pipe holds would block in the write,
    # main loop and AT-SPI replies with it, while the walk waited on it.
    with tempfile.TemporaryFile(mode="w+") as log:
        fixture = subprocess.Popen(
            command,
            stdout=subprocess.DEVNULL,
            stderr=log,
            env=env,
        )
        passed = False
        try:
            Atspi.init()
            fixture_root = find_fixture(fixture)
            settle(fixture_root)
            if language == "en":
                assert_tree(fixture_root)
            else:
                assert_translated(fixture_root, language)
            passed = True
            return 0
        finally:
            fixture.terminate()
            try:
                fixture.wait(timeout=5)
            except subprocess.TimeoutExpired:
                fixture.kill()
                fixture.wait()
            # `flatpak run` is a launcher: the application lives in its own
            # sandbox, and is stopped there too, so that the next language's
            # run starts a fresh instance instead of activating this one.
            if flatpak_app is not None:
                subprocess.run(
                    ["flatpak", "kill", flatpak_app],
                    stdout=subprocess.DEVNULL,
                    stderr=subprocess.DEVNULL,
                    check=False,
                )
            # The terminate above is what ends a fixture, so its own status
            # says little; a failed check is what makes its log worth reading.
            if not passed or fixture.returncode not in (0, -15):
                log.seek(0)
                stderr = log.read()
                if stderr:
                    print(stderr, file=sys.stderr)


if __name__ == "__main__":
    raise SystemExit(main())
