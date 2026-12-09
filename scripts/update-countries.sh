#!/bin/sh
# Points the Dockerfile at another month of DB-IP's free country list (#460).
# Usage: scripts/update-countries.sh 2027-01
# Downloads the file once to check it opens as gzip, and writes its SHA-256
# into the Dockerfile, so every build gets exactly that list.
set -eu
month=${1:?give the month, like 2027-01}
case $month in
  [0-9][0-9][0-9][0-9]-[0-1][0-9]) ;;
  *) echo "The month looks like 2027-01." >&2; exit 1 ;;
esac
here=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
curl -fsS --max-time 300 -o "$tmp/c.gz" "https://download.db-ip.com/free/dbip-country-lite-$month.mmdb.gz"
gzip -t "$tmp/c.gz"
sum=$(sha256sum "$tmp/c.gz" | cut -d' ' -f1)
sed -i -e "s/^ARG COUNTRIES_MONTH=.*/ARG COUNTRIES_MONTH=$month/" \
       -e "s/^ARG COUNTRIES_SHA256=.*/ARG COUNTRIES_SHA256=$sum/" "$here/Dockerfile"
echo "Dockerfile now uses $month ($sum)."
