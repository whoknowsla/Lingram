# Introduction

Lingram is a Telegram client for Linux built for the keyboard and the screen
reader first. Everything it does can be reached and operated with the
keyboard alone, every control has a name and a role that a screen reader can
announce, and changes you cannot see, such as a message arriving or the
connection dropping, are spoken. It is developed and tested with the Orca
screen reader on the Linux desktop.

Sighted use is supported as well. Lingram has an ordinary visual layout, with
the chat list beside the open conversation, and it follows the desktop's light
or dark style unless you choose one in Settings. Nothing in this guide depends
on seeing the screen: controls are described by their names and by the keys
that reach them.

## Who Lingram is for

- People who are blind or have low vision and use a screen reader, Orca in
  particular.
- People who work with the keyboard only.
- Anyone who wants a Telegram client whose every task can be done without a
  pointer.

Lingram signs in to an ordinary Telegram account. Your chats, groups and
channels are the same ones you see in Telegram on your phone or in any other
Telegram app, and messages you send from Lingram appear there too. Up to ten
accounts can be signed in at once.

## Current status

This guide describes the newest release of Lingram; Settings, About shows
which version you are running. Releases are numbered so that the number says
what to expect: a release that only changes its last part, such as 1.0.1
after 1.0.0, fixes problems and changes nothing you rely on; one that changes
the middle part, such as 1.1.0, adds features; and one that changes the first
part, such as 2.0.0, changes or removes something you may be used to, such as
a default key. Each release's notes, and the `CHANGELOG.md` file that comes
with it, say what changed. To install a release, or to build Lingram from
source, see [Installation](installation.md).

What Lingram cannot do yet is listed in [Limitations](limitations.md).

## What this guide covers

The pages follow the order in which you are likely to need them.

- [Installation](installation.md): installing with one command, as a
  Flatpak, a deb or rpm package or a release archive, what your system
  needs, updating and removing, and where a copy you build yourself looks
  for its Telegram API credentials.
- [First launch and signing in](getting-started.md): signing in with your
  phone number or a QR code, the login code, email and two-step verification
  steps, what the messages about your password store mean, and where Lingram
  keeps its data.
- [Finding your way around](navigation.md): the window's tabs, the navigation
  menu, the chat list, the parts of a conversation in Tab order, context menus,
  how Escape steps back, split view and using several accounts.
- [Messages](messages.md): how a message is read aloud, moving through the
  history, sending, formatting, replying, editing, forwarding, deleting,
  selecting several messages, reactions, searching a conversation, comments,
  bot buttons, links, polls and payments.
- [Chats, groups and channels](chats.md): the chat list's actions, archived
  chats, finding people and chats, secret chats, blocking, the chat
  information window, creating and editing groups and channels, forum topics,
  moderation and reporting.
- [Media and attachments](media.md): photos, videos, music, voice messages,
  files, and attaching things to a message.
- [Calls and video chats](calls.md): voice and video calls with one person,
  and group video chats.
- [Settings](settings.md): every settings category and what it changes.
- [Keyboard shortcuts](keyboard-shortcuts.md): the complete list of keys, and
  how to change the ones that can be changed.
- [Accessibility guide](accessibility.md): how Lingram works with a screen
  reader, and how much it announces.
- [Troubleshooting](troubleshooting.md): what to do when something does not
  work.
- [Limitations](limitations.md): what Lingram does not do, or does not do yet.

## Developer documentation

If you want to build Lingram, change it or understand how it works inside, see
the [developer documentation](../developer/introduction.md).
