# Lingram documentation

Lingram's documentation is two books, written for two different readers.

- The [User Guide](user-guide/introduction.md) is for people who use
  Lingram: installing it, signing in, and doing everything by keyboard and
  with a screen reader. It needs no knowledge of Rust, GTK or TDLib.
- The [Developer Documentation](developer/introduction.md) is for people
  who work on Lingram: its architecture, development environment, testing,
  accessibility rules and contribution workflow.

Both books are plain Markdown and read normally here on GitHub. Each also
builds into a searchable website with [mdBook](https://rust-lang.github.io/mdBook/).

## Building the books

Install mdBook 0.5.4 (the version CI uses), then from the repository root:

```sh
mdbook build docs/user-guide
mdbook build docs/developer
python3 scripts/check-docs.py
```

The books are written to `target/book/user-guide/` and
`target/book/developer/`; open `index.html` in either. `scripts/check-docs.py`
checks that every page is listed in its book's `SUMMARY.md`, that every
listed page exists, and that every link between pages, including links
between the two books, points at a file and heading that exist.

## Writing documentation

Each book's pages sit beside its `book.toml` instead of in a `src/`
subdirectory. That keeps a link from one book to the other, such as
`../developer/testing.md`, correct both on GitHub and in the built
websites. Link to a book's first page as `introduction.md`.

Pages describe what Lingram does today. Before documenting a feature,
find it in the code; record limitations plainly in the User Guide's
[Limitations](user-guide/limitations.md) page rather than describing
unfinished work as done. The developer book's
[Contributing](developer/contributing.md) page lists the writing
conventions.
