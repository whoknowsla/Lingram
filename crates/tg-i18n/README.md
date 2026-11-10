# tg-i18n

Lingram's wording, per language. Every sentence Lingram shows or speaks comes
from a [Project Fluent](https://projectfluent.org/) catalog under
`locales/<language>/`. English (`en`) is the default and the fallback;
Turkish (`tr`) is complete. The catalogs are compiled into the binary by
`build.rs`, so nothing has to be installed beside it.

How to add or change a message, add a language, and write Turkish wording is
described in the developer documentation's
[Localization](../../docs/developer/localization.md) page.
