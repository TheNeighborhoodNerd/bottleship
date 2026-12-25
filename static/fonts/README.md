# Bundled fonts

Bottleship's pages may not load fonts from other websites, so the fonts offered on the Look page
ship inside Bottleship. All are under the SIL Open Font License 1.1 (the licence text is next to
each font: `*-OFL.txt`). Each one in the table below is cut down to Latin, Latin-1 Supplement and
Latin Extended-A (plus general punctuation, the euro and trade mark signs, and a few arrows), as
WOFF2, regular and bold, so each file is 12 to 37 KB. OpenDyslexic is shipped whole instead (see
its section below).

| Font | Upstream | Files |
|---|---|---|
| Atkinson Hyperlegible (Braille Institute) | `ofl/atkinsonhyperlegible/` in github.com/google/fonts | `atkinson-regular.woff2`, `atkinson-bold.woff2` |
| Literata | `ofl/literata/` (variable font; weight 400 and 700 at optical size 14) | `literata-regular.woff2`, `literata-bold.woff2` |
| Nunito | `ofl/nunito/` (variable font; weight 400 and 700) | `nunito-regular.woff2`, `nunito-bold.woff2` |
| Geist (Vercel) | `ofl/geist/` (variable font; weight 400 and 700) | `geist-regular.woff2`, `geist-bold.woff2` |
| Geist Mono (Vercel), the Default theme's labels | `ofl/geistmono/` (variable font; weight 400 and 600) | `geist-mono-regular.woff2`, `geist-mono-semibold.woff2` |

Source: https://github.com/google/fonts at commit `7af0d90b4d532ffa4b041937b560c6df4e7b1e95`
(fetched 2026-11-16).

To rebuild them (needs Python 3; downloads go to `~/.cache`, never into the repository):

```sh
python3 -m venv ~/.cache/fonttools-venv
~/.cache/fonttools-venv/bin/pip install fonttools brotli
scripts/make-fonts.sh
```

The script fetches each upstream file from the commit above, makes the regular and bold instances
of the variable fonts with `fonttools varLib.instancer`, and cuts each one with:

```sh
pyftsubset FONT.ttf --unicodes=U+0000-017F,U+2000-206F,U+20AC,U+2122,U+2190-2193,U+2212 \
  --flavor=woff2 --layout-features='*' --no-hinting --desubroutinize --output-file=OUT.woff2
```

## OpenDyslexic

OpenDyslexic (Abbie Gonzalez) is on the Look page too, for readers with dyslexia. It is under the
SIL Open Font License 1.1 with the Reserved Font Name "OpenDyslexic" (`opendyslexic-OFL.txt`). A
cut-down copy counts as a changed font and may not carry that name, so these are the author's own
WOFF2 files, unchanged (about 101 and 106 KB, all the characters the font has).

| File | Upstream (github.com/antijingoist/opendyslexic, commit `1824da5c0e41dc3e13ffc7f3a636dcaf695d61b7`, fetched 2026-11-29) | SHA-256 |
|---|---|---|
| `opendyslexic-regular.woff2` | `compiled/OpenDyslexic-Regular.woff2` | `0441bc21071e42db57c217f93fbc48d3b55a2987c02814c94dc93621c42e8695` |
| `opendyslexic-bold.woff2` | `compiled/OpenDyslexic-Bold.woff2` | `b534a0b84ef3cca941ebdb506ce3f4e0010aa4ef881271bac8b6959dbf694fbf` |
| `opendyslexic-OFL.txt` | `OFL.txt` | |

`scripts/make-fonts.sh` does not touch them; to update, download the two files and the licence
from a newer commit and change the table above.

Other writing systems (Greek, Cyrillic, Arabic, Hebrew, CJK) are not in these files; the page's font
list always ends with the system fonts, so those still show.

## The wordmark

`corsair-regular.woff2` (Bottleship Corsair) draws Bottleship's name in the top bar. It is Pirata
One (`ofl/pirataone/PirataOne-Regular.ttf` in github.com/google/fonts), OFL 1.1
(`corsair-OFL.txt`), cut down and renamed because its licence reserves the name "Pirata".

## Jellyfin and Plex button fonts (#479)

Used only on the Sign in with Jellyfin / Plex and Import users buttons (`.btn-jellyfin`,
`.btn-plex` in `static/bottleship.css`). From google/fonts commit `7af0d90b`, SIL OFL 1.1, no
reserved font names; each licence text is bundled beside its file. Downloaded 2026-12-06.

| File | Family in Bottleship | Source | Licence |
|---|---|---|---|
| `notosans-semibold.woff2` | Bottleship Noto Sans (Jellyfin's font) | `ofl/notosans/NotoSans[wdth,wght].ttf` | OFL 1.1, `notosans-OFL.txt` |
| `opensans-semibold.woff2` | Bottleship Open Sans (Plex's open font) | `ofl/opensans/OpenSans[wdth,wght].ttf` | OFL 1.1, `opensans-OFL.txt` |

```sh
python3 -m fontTools.varLib.instancer "NotoSans[wdth,wght].ttf" wght=600 wdth=100 -o notosans-600.ttf
python3 -m fontTools.subset notosans-600.ttf --unicodes="U+0000-024F,U+2000-206F,U+20AC,U+2122" \
  --flavor=woff2 --layout-features='*' --no-hinting --desubroutinize --output-file=notosans-semibold.woff2
# ... and the same for Open Sans (opensans-semibold.woff2)
```

Sizes: Noto Sans 34 KB, Open Sans 17 KB.
