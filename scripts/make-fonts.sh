#!/bin/sh
# Rebuilds static/fonts/*.woff2 from the upstream font files (see static/fonts/README.md).
# Needs: python3 -m venv ~/.cache/fonttools-venv && ~/.cache/fonttools-venv/bin/pip install fonttools brotli
set -eu
COMMIT=7af0d90b4d532ffa4b041937b560c6df4e7b1e95
BASE="https://raw.githubusercontent.com/google/fonts/$COMMIT/ofl"
SRC="$HOME/.cache/fonts-src"
VENV="$HOME/.cache/fonttools-venv/bin"
OUT="$(cd "$(dirname "$0")/.." && pwd)/static/fonts"
UNICODES="U+0000-017F,U+2000-206F,U+20AC,U+2122,U+2190-2193,U+2212"
mkdir -p "$SRC" "$OUT"

get() { [ -f "$SRC/$2" ] || curl -fsSL "$BASE/$1" -o "$SRC/$2"; }
cut() { # input output
  "$VENV/pyftsubset" "$1" --unicodes="$UNICODES" --flavor=woff2 --layout-features='*' \
    --no-hinting --desubroutinize --output-file="$2"
}

get "atkinsonhyperlegible/AtkinsonHyperlegible-Regular.ttf" atkinson-regular.ttf
get "atkinsonhyperlegible/AtkinsonHyperlegible-Bold.ttf" atkinson-bold.ttf
get "atkinsonhyperlegible/OFL.txt" atkinson-OFL.txt
get "literata/Literata%5Bopsz,wght%5D.ttf" literata-var.ttf
get "literata/OFL.txt" literata-OFL.txt
get "nunito/Nunito%5Bwght%5D.ttf" nunito-var.ttf
get "nunito/OFL.txt" nunito-OFL.txt

cut "$SRC/atkinson-regular.ttf" "$OUT/atkinson-regular.woff2"
cut "$SRC/atkinson-bold.ttf" "$OUT/atkinson-bold.woff2"
for font in literata nunito; do
  axes=""; [ "$font" = literata ] && axes="opsz=14"
  for weight in 400 700; do
    name=regular; [ $weight = 700 ] && name=bold
    "$VENV/fonttools" varLib.instancer "$SRC/$font-var.ttf" $axes wght=$weight \
      --output "$SRC/$font-$name.ttf" >/dev/null
    cut "$SRC/$font-$name.ttf" "$OUT/$font-$name.woff2"
  done
done
get "geist/Geist%5Bwght%5D.ttf" geist-var.ttf
get "geist/OFL.txt" geist-OFL.txt
get "geistmono/GeistMono%5Bwght%5D.ttf" geist-mono-var.ttf
for part in "geist 400 regular" "geist 700 bold" "geist-mono 400 regular" "geist-mono 600 semibold"; do
  set -- $part
  "$VENV/fonttools" varLib.instancer "$SRC/$1-var.ttf" wght=$2 --output "$SRC/$1-$3.ttf" >/dev/null
  cut "$SRC/$1-$3.ttf" "$OUT/$1-$3.woff2"
done
cp "$SRC/geist-OFL.txt" "$OUT/geist-OFL.txt"
cp "$SRC/atkinson-OFL.txt" "$OUT/atkinson-OFL.txt"
cp "$SRC/literata-OFL.txt" "$OUT/literata-OFL.txt"
cp "$SRC/nunito-OFL.txt" "$OUT/nunito-OFL.txt"
ls -l "$OUT"
