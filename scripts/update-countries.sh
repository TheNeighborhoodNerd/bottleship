#!/bin/sh
# Points the Dockerfile at another month of DB-IP's free country and city lists
# (#460, #517).
# Usage: scripts/update-countries.sh 2027-01
# Downloads each file once to check it opens as gzip, and writes its SHA-256
# into the Dockerfile, so every build gets exactly those lists.
set -eu
month=${1:?give the month, like 2027-01}
case $month in
  [0-9][0-9][0-9][0-9]-[0-1][0-9]) ;;
  *) echo "The month looks like 2027-01." >&2; exit 1 ;;
esac
here=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
for kind in country city; do
  curl -fsS --max-time 900 -o "$tmp/$kind.gz" "https://download.db-ip.com/free/dbip-$kind-lite-$month.mmdb.gz"
  gzip -t "$tmp/$kind.gz"
done
countries=$(sha256sum "$tmp/country.gz" | cut -d' ' -f1)
cities=$(sha256sum "$tmp/city.gz" | cut -d' ' -f1)
sed -i -e "s/^ARG COUNTRIES_MONTH=.*/ARG COUNTRIES_MONTH=$month/" \
       -e "s/^ARG COUNTRIES_SHA256=.*/ARG COUNTRIES_SHA256=$countries/" \
       -e "s/^ARG CITIES_SHA256=.*/ARG CITIES_SHA256=$cities/" "$here/Dockerfile"
echo "Dockerfile now uses $month (countries $countries, cities $cities)."
