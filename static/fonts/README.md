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

## The fun themes' fonts (step 26)

Each fun theme's scene names its own fonts (`src/theme/scenes/<key>.rs`). They are served from
this folder like the others, cut the same way but keeping Latin Extended-B (`U+0000-024F`). The
notes below are each theme's own record of where its files came from.

### Cyberpunk fonts (for static/fonts/README.md)

All three are SIL Open Font License 1.1, taken from the google/fonts repository on 2026-11-21
(the same families the Neighborhood Nerd uses). Licence text beside each file.

| File | Family in CSS | Source | Licence |
|---|---|---|---|
| `michroma-regular.woff2` | Bottleship Michroma (400) | `ofl/michroma/Michroma-Regular.ttf` | `michroma-OFL.txt` |
| `exo2-regular.woff2` | Bottleship Exo 2 (400) | `ofl/exo2/Exo2[wght].ttf`, instanced at 400 | `exo2-OFL.txt` |
| `exo2-bold.woff2` | Bottleship Exo 2 (700) | `ofl/exo2/Exo2[wght].ttf`, instanced at 700 | `exo2-OFL.txt` |
| `jetbrains-mono-regular.woff2` | Bottleship JetBrains Mono (400) | `ofl/jetbrainsmono/JetBrainsMono[wght].ttf`, instanced at 400 | `jetbrains-mono-OFL.txt` |

Made with:

```sh
python3 -m fontTools.varLib.instancer Exo2[wght].ttf wght=400 -o exo2-400.ttf   # and wght=700
python3 -m fontTools.varLib.instancer JetBrainsMono[wght].ttf wght=400 -o jbm-400.ttf
python3 -m fontTools.subset <file>.ttf --unicodes="U+0000-024F,U+2000-206F,U+20AC,U+2122" \
  --flavor=woff2 --layout-features='*' --output-file=<name>.woff2
```

Sizes: Michroma 20.3 KB, Exo 2 21.6 and 22.6 KB, JetBrains Mono 21.8 KB.

Decided by Claude, 2026-11-21, because the brief asks for 400 and 700: Exo 2 ships those two
weights (the mockup's 600 shows as 700), and Michroma and JetBrains Mono ship 400 only, as
Michroma has no bold and the mono face is used only for small labels.

### Glitter fonts (for static/fonts/README.md)

| File | Family | Licence | Source |
|---|---|---|---|
| `pacifico-regular.woff2` | Bottleship Pacifico (display: the site name and big headings) | SIL OFL 1.1, `pacifico-OFL.txt` | `https://github.com/google/fonts/tree/main/ofl/pacifico` (`Pacifico-Regular.ttf`, a static font with one weight) |
| `nunito-regular.woff2`, `nunito-bold.woff2` | Bottleship nunito (body) | already bundled, see the Nunito entry | reused as they are, not added again |

Subset command (2026-11-21, 50 KB):

```sh
python3 -m fontTools.subset Pacifico-Regular.ttf --unicodes="U+0000-024F,U+2000-206F,U+20AC,U+2122" \
  --flavor=woff2 --layout-features='*' --output-file=pacifico-regular.woff2
```

### Gothic fonts (notes for `static/fonts/README.md`)

All three are under the SIL Open Font License 1.1; the licence text is next to each font
(`static/fonts/<family>-OFL.txt`). Source: https://github.com/google/fonts at commit
`06bfe0d62a98375cb09c942fa18e68bd32cff057` (fetched 2026-11-21). Each is a variable font,
instanced to the weights the Gothic mockup uses and cut down to Latin, Latin-1 and Latin
Extended-A.

| Font | Upstream | Weight | File | Size |
|---|---|---|---|---|
| Grenze Gotisch (Omnibus-Type) | `ofl/grenzegotisch/GrenzeGotisch[wght].ttf` | 700 | `grenze-gotisch-bold.woff2` | 25 KB |
| Cormorant Garamond (Christian Thalmann) | `ofl/cormorantgaramond/CormorantGaramond[wght].ttf` | 500, 700 | `cormorant-garamond-medium.woff2`, `cormorant-garamond-bold.woff2` | 52 KB, 49 KB |
| Cinzel (Natanael Gama) | `ofl/cinzel/Cinzel[wght].ttf` | 600 | `cinzel-semibold.woff2` | 25 KB |

Decided by Claude, 2026-11-21, because the mockup sets body text at 500 (Cormorant's 400 is too
thin on the dark page) and the spaced capitals at 600: those weights are bundled instead of 400.

To rebuild (fonttools and brotli):

```sh
python3 -m fontTools.varLib.instancer "GrenzeGotisch[wght].ttf" wght=700 -o gg700.ttf
python3 -m fontTools.varLib.instancer "CormorantGaramond[wght].ttf" wght=500 -o cg500.ttf
python3 -m fontTools.varLib.instancer "CormorantGaramond[wght].ttf" wght=700 -o cg700.ttf
python3 -m fontTools.varLib.instancer "Cinzel[wght].ttf" wght=600 -o ci600.ttf
python3 -m fontTools.subset gg700.ttf --unicodes="U+0000-024F,U+2000-206F,U+20AC,U+2122" \
  --flavor=woff2 --layout-features='*' --output-file=grenze-gotisch-bold.woff2
# ... and the same for cormorant-garamond-medium, cormorant-garamond-bold, cinzel-semibold
```

### Pirate fonts (for `static/fonts/README.md`)

All three come from the google/fonts repository (`ofl/`), under the SIL Open Font License 1.1.
Each licence text is bundled beside its files.

| Files | Family in Bottleship | Source | Licence |
|---|---|---|---|
| `corsair-regular.woff2` | Bottleship Corsair (display: headings, site name) | Pirata One, `ofl/pirataone/PirataOne-Regular.ttf` | OFL 1.1, `corsair-OFL.txt` |
| `alegreya-regular.woff2`, `alegreya-bold.woff2` | Bottleship Alegreya (body) | Alegreya, `ofl/alegreya/Alegreya[wght].ttf` (variable) | OFL 1.1, `alegreya-OFL.txt` |
| `im-fell-english-sc-regular.woff2` | Bottleship IM Fell (menu, tagline, small headings) | IM Fell English SC, `ofl/imfellenglishsc/IMFeENsc28P.ttf` | OFL 1.1, `im-fell-english-sc-OFL.txt` |
| `swash-regular.woff2` | Bottleship Swash (headings, #478) | Berkshire Swash, `ofl/berkshireswash/BerkshireSwash-Regular.ttf` | OFL 1.1, `swash-OFL.txt` |

**Pirata One is renamed.** Its licence reserves the font name "Pirata", and a cut-down copy is a
modified version, which may not use a reserved name. So the cut-down copy is called "Bottleship
Corsair": in the font's own name table (IDs 1, 3, 4, 6, 16), in its file name and in the CSS. The
licence text, with its copyright line, is unchanged. (Decided by Claude, 2026-11-21, because OFL
section 3 asks for this.)

How they were cut down (fontTools 4):

```sh
U="U+0000-024F,U+2000-206F,U+20AC,U+2122"
# Alegreya is a variable font: fix it at 400 and 700 first.
python3 -m fontTools.varLib.instancer 'Alegreya[wght].ttf' wght=400 -o Alegreya-400.ttf
python3 -m fontTools.varLib.instancer 'Alegreya[wght].ttf' wght=700 -o Alegreya-700.ttf
python3 -m fontTools.subset PirataOne-Regular.ttf --unicodes="$U" --flavor=woff2 --layout-features='*' --output-file=pirata.woff2
python3 -m fontTools.subset Alegreya-400.ttf --unicodes="$U" --flavor=woff2 --layout-features='*' --output-file=alegreya-regular.woff2
python3 -m fontTools.subset Alegreya-700.ttf --unicodes="$U" --flavor=woff2 --layout-features='*' --output-file=alegreya-bold.woff2
python3 -m fontTools.subset IMFeENsc28P.ttf --unicodes="$U" --flavor=woff2 --layout-features='*' --output-file=im-fell-english-sc-regular.woff2
# Rename the Pirata One copy (reserved font name):
python3 - <<'EOF'
from fontTools.ttLib import TTFont
f = TTFont("pirata.woff2")
names = {1: "Bottleship Corsair", 3: "Bottleship Corsair Regular", 4: "Bottleship Corsair",
         6: "BottleshipCorsair-Regular", 16: "Bottleship Corsair"}
for record in f["name"].names:
    if record.nameID in names:
        record.string = names[record.nameID]
f.flavor = "woff2"
f.save("corsair-regular.woff2")
EOF
```

Sizes: Corsair 11 KB, Alegreya 35 KB and 37 KB, IM Fell English SC 60 KB (all under 64 KB).

**Berkshire Swash is renamed too** (#478, 2026-12-05): its licence reserves the name "Berkshire
Swash", so the cut-down copy is "Bottleship Swash" (name IDs 1, 3, 4, 6, 16), cut and renamed the
same way as Corsair from google/fonts commit `7af0d90b`, `--unicodes="U+0000-024F,U+2000-206F,U+20AC,U+2122"`.
Size: 20 KB.

### Pride fonts (notes for `static/fonts/README.md`)

| File | Family | Weight | Source | Licence |
|---|---|---|---|---|
| `bungee-400.woff2` | Bottleship Bungee (display: site name, headings) | 400 | `https://github.com/google/fonts/tree/main/ofl/bungee` (`Bungee-Regular.ttf`) | SIL OFL 1.1, `bungee-OFL.txt` |
| `rubik-400.woff2` | Bottleship Rubik (body) | 400 | `https://github.com/google/fonts/tree/main/ofl/rubik` (`Rubik[wght].ttf`, variable) | SIL OFL 1.1, `rubik-OFL.txt` |
| `rubik-700.woff2` | Bottleship Rubik (body, bold) | 700 | same | same |

Downloaded 2026-11-21. Rubik is a variable font, so it was first cut to fixed weights:

```sh
python3 -m fontTools.varLib.instancer "Rubik[wght].ttf" wght=400 -o rubik400.ttf
python3 -m fontTools.varLib.instancer "Rubik[wght].ttf" wght=700 -o rubik700.ttf
```

Then each file was cut down to Latin, Latin-1 and Latin Extended-A:

```sh
python3 -m fontTools.subset <file>.ttf --unicodes="U+0000-024F,U+2000-206F,U+20AC,U+2122" \
  --flavor=woff2 --layout-features='*' --output-file=<name>-<weight>.woff2
```

Sizes: Bungee 29 KB, Rubik 24 KB each.

### Punk fonts (step 26)

All from the google/fonts GitHub repository, `main` at commit
`06bfe0d62a98375cb09c942fa18e68bd32cff057` (2026-11-21). Licence text beside each file.

| File | Family in CSS | Upstream | Licence |
|---|---|---|---|
| `anton-regular.woff2` | Bottleship Anton | `ofl/anton/Anton-Regular.ttf` | OFL 1.1 (`anton-OFL.txt`) |
| `archivo-regular.woff2`, `archivo-bold.woff2` | Bottleship Archivo | `ofl/archivo/Archivo[wdth,wght].ttf`, instanced to wght 400 and 700 at wdth 100 | OFL 1.1 (`archivo-OFL.txt`) |
| `stencil-bold.woff2` | Bottleship Stencil | `ofl/stardosstencil/StardosStencil-Bold.ttf` | OFL 1.1 (`stencil-OFL.txt`) |
| `special-elite-regular.woff2` | Bottleship Special Elite | `apache/specialelite/SpecialElite-Regular.ttf` | Apache 2.0 (`special-elite-LICENSE.txt`) |
| `permanent-marker-regular.woff2` | Bottleship Permanent Marker | `apache/permanentmarker/PermanentMarker-Regular.ttf` | Apache 2.0 (`permanent-marker-LICENSE.txt`) |

Stardos Stencil's licence reserves the names "Stardos" and "Stardos Stencil" for unmodified
copies, and a subset is a modified copy, so the font's own name table was renamed to
"Bottleship Stencil" (name IDs 1, 3, 4 and 6; 16 and 17 removed) with fontTools before cutting.
Decided by Claude, 2026-11-21, because that is what OFL section 3 asks of a Reserved Font Name.

Variable font (Archivo) first:

```sh
python3 -m fontTools.varLib.instancer 'Archivo[wdth,wght].ttf' wght=400 wdth=100 -o archivo-400.ttf
python3 -m fontTools.varLib.instancer 'Archivo[wdth,wght].ttf' wght=700 wdth=100 -o archivo-700.ttf
```

Then each file:

```sh
python3 -m fontTools.subset FONT.ttf --unicodes="U+0000-024F,U+2000-206F,U+20AC,U+2122" \
  --flavor=woff2 --layout-features='*' --output-file=OUT.woff2
```

Sizes: Anton 31.6 KB, Archivo 18.3 + 18.2 KB, Stencil 14.8 KB, Special Elite 59.0 KB,
Permanent Marker 29.4 KB (all under 64 KB).

### Jellyfin and Plex button fonts (#479)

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

### Starship font (2026-12-11)

From the google/fonts GitHub repository, `main` at commit `95f4904fc8bcf26d3420fe315560c96417c6dec7`.
Licence text beside the files. The variable font was instanced at weights 400 and 700 and cut to
the same Latin range as the others (`fontTools.varLib.instancer`, then `fontTools.subset` with
`--layout-features='*' --no-hinting --desubroutinize`). Its licence reserves no font name.

| File | Family in CSS | Upstream | Licence |
|---|---|---|---|
| `antonio-regular.woff2`, `antonio-bold.woff2` | Bottleship Antonio | `ofl/antonio/Antonio[wght].ttf` | OFL 1.1 (`antonio-OFL.txt`) |
