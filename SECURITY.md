# Security policy

## Supported versions

Only the latest release is supported. Security fixes are made on the `main`
branch and published in a new release, usually a patch release (for example
1.0.1 after 1.0.0); `CHANGELOG.md` lists them under **Security**. Older
releases do not receive fixes, so update to the latest one.

## Reporting a vulnerability

Please report security vulnerabilities privately, not in a public issue,
pull request or discussion.

Use GitHub's private vulnerability reporting for this repository: open the
repository's **Security** tab and choose **Report a vulnerability**. The
report is visible only to you and the maintainers.

If the **Report a vulnerability** option is not available, open a public
issue that says only that you have a security report and asks for a
private way to send it. Do not include any details of the vulnerability in
that issue.

A useful report says:

- what the vulnerability is and what an attacker could do with it;
- the steps or the input needed to reproduce it;
- the Lingram commit or version, and your Linux distribution and desktop;
- any proposed fix, if you have one.

Never include your Telegram API credentials (`.env`), your phone number,
login codes, passwords, message content or log files that contain them.
Remove them, or describe them instead.

## What happens next

The maintainers acknowledge the report, investigate it, and keep you
informed while a fix is prepared. The vulnerability is disclosed publicly
once a fix is available, crediting you unless you prefer otherwise.

## Scope

In scope: Lingram's own code in this repository, its build and release
workflows, and the release archives they produce. Problems in TDLib,
NTgCalls, GTK, GStreamer, libmpv or other third-party components should be
reported to those projects; if Lingram uses one of them unsafely, that is in
scope here.

The security design that contributors must preserve is described in the
developer documentation's [Security](docs/developer/security.md) page.
