# Contributing to Lingram

Thank you for helping. Lingram's main user is blind and uses Orca and a
keyboard only, so accessibility is part of correctness here: a change that
cannot be reached, named or understood without sight is a broken change,
however it looks.

The full contributor guide is the developer documentation's
[Contributing](docs/developer/contributing.md) page. This file is the short
version.

## Before you start

- Set up a build with
  [Development environment](docs/developer/getting-started.md).
- Read the [Architecture overview](docs/developer/architecture.md), the
  [Accessibility rules](docs/developer/accessibility-rules.md) and the
  [Design decisions and invariants](docs/developer/design-decisions.md)
  that cover the area you are changing.
- For a large change, open an issue first so the approach can be agreed.

## Checks every pull request must pass

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

If you changed the interface, also run `scripts/check-atspi.sh` (it needs
Xvfb and Python with AT-SPI) and say in the pull request what you checked
with Orca and what you could not check. If you changed `docs/`, build both
books and run `python3 scripts/check-docs.py`.

## Commits

- One logical change per commit.
- [Conventional Commits](https://www.conventionalcommits.org/) subjects:
  `fix(composer): keep formatting when an edit is cancelled`. Types in use
  are `feat`, `fix`, `refactor`, `perf`, `test`, `docs`, `build`, `ci`,
  `style` and `chore`; the scope is the module or area.
- Imperative subject of at most 72 characters; a body that says why, and
  what a reviewer could not see from the diff.

## Pull requests

Describe the change, how you verified it, and anything you could not
verify. Update the documentation in the same pull request:

- user-visible behaviour, keys or settings: the
  [User Guide](docs/user-guide/introduction.md), including
  [Keyboard shortcuts](docs/user-guide/keyboard-shortcuts.md), and a line
  under `## Unreleased` in [CHANGELOG.md](CHANGELOG.md);
- a new rule the code must keep: the developer documentation, never a
  separate notes file.

## Security

Report vulnerabilities privately as described in [SECURITY.md](SECURITY.md).
Never commit credentials: `.env` files are ignored, and only the empty
`.env.example` is tracked.

## License

By contributing, you agree that your contribution is licensed under the GNU
General Public License, version 3 or later, as the rest of Lingram is.
