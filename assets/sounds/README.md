# Sound effects

`sent.mp3`, `received.mp3`, and the six `voip_*.mp3` call effects are taken from
[Unigram](https://github.com/UnigramDev/Unigram)
(`Telegram/Assets/Audio/`), which is distributed under the GNU General Public
License v3.0 — the same license as this project.

They are embedded into the binary at build time by
`crates/tg-gtk/src/sounds.rs`, so release artifacts need no asset directory.
