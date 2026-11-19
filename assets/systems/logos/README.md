# Console marks

Marks Big Picture's Systems tab shows in place of a system's name
(`crates/feature-bigpicture/src/logos.rs`). A file is named by the system's id in
`assets/engines/systems.json`; a system without one shows its name as text.

**Trademarks.** Every mark is a trademark of its owner (Nintendo, Sega, Sony). They
are used only to identify the system a game belongs to, and imply no endorsement.

**Colour.** Each file is one-colour SVG whose fills are `currentColor`: Irori draws it
in the theme's text colour, so it reads on dark and light themes. The files from
Wikimedia Commons had their fill colours replaced by `currentColor` (their editor
metadata and XML declaration were dropped, a `viewBox` was added to `sms.svg`); the paths
are unchanged. The Simple Icons files only gained `fill="currentColor"` on the root.

## From Simple Icons (CC0 1.0)

[Simple Icons](https://github.com/simple-icons/simple-icons) 13.21.0 (`icons/<slug>.svg`,
<https://cdn.jsdelivr.net/npm/simple-icons@13.21.0/icons/<slug>.svg>). The project
releases its icon files under CC0 1.0 Universal; the brands remain their owners'.

| File | Simple Icons slug |
| --- | --- |
| `psx.svg` | `playstation` |
| `ps2.svg` | `playstation2` |
| `ps3.svg` | `playstation3` |
| `ps4.svg` | `playstation4` |
| `ps5.svg` | `playstation5` |
| `psp.svg` | `playstationportable` |
| `psvita.svg` | `playstationvita` |
| `gamecube.svg` | `nintendogamecube` |
| `wii.svg` | `wii` |
| `wiiu.svg` | `wiiu` |
| `3ds.svg` | `nintendo3ds` |
| `nds.svg` | `nintendods` |
| `switch.svg` | `nintendoswitch` |

## From Wikimedia Commons (public domain as marked there)

Each file page marks the work "Public domain" (a text logo below the threshold of
originality) and "trademarked".

| File | Commons page | Author as given there |
| --- | --- | --- |
| `snes.svg` | <https://commons.wikimedia.org/wiki/File:Super_Nintendo_Entertainment_System_logo.svg> | Apollolux |
| `sms.svg` | <https://commons.wikimedia.org/wiki/File:Master_System_Logo.svg> | "All copyrights and trademarks owned by Sega Corporation (KK Sega)" (fan-made recreation) |
| `n64.svg` | <https://commons.wikimedia.org/wiki/File:Nintendo_64_wordmark.svg> | Nintendo |
| `dreamcast.svg` | <https://commons.wikimedia.org/wiki/File:Dreamcast_logo.svg> | Sega - Kenji Eno |

## Adding one

Use a clean one-colour mark from Wikimedia Commons or Simple Icons, never a redrawn one.
Put it here as `<system id>.svg` with `currentColor` fills, add it to the `logos!` list in
`logos.rs` and to the table above. A test checks that every file is listed and names a
system in the catalog.
