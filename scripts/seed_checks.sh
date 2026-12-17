#!/bin/bash
# Seeds 200 made-up web checks into a TEST copy's data folder, for looking at the Monitor page with
# a full list. They ask a throwaway local server (127.0.0.1:$PORT; any answer below 500 is up). Every 17th check asks
# the next port, where nothing listens, so the list has down checks too.
# Stop the test copy first; start it again afterwards. Never use a real data folder.
#   usage: scripts/seed_checks.sh <data-dir> [port]   (default port 18999)
set -euo pipefail
data=${1:?usage: seed_checks.sh <data-dir> [port]}
port=${2:-18999}
db="$data/bottleship.db"
[ -f "$db" ] || { echo "no database at $db (start the test copy once first)" >&2; exit 1; }
{
  echo "BEGIN;"
  for n in $(seq 1 200); do
    p=$port; [ $((n % 17)) -eq 0 ] && p=$((port + 1))
    printf "INSERT OR IGNORE INTO web_checks (name, address, made_at) VALUES ('Example check %03d', 'http://127.0.0.1:%s/page/%d', strftime('%%s','now'));\n" "$n" "$p" "$n"
  done
  echo "COMMIT;"
} | sqlite3 "$db"
echo "seeded 200 checks; serve them with: python3 -m http.server $port --bind 127.0.0.1 (it answers 404 to these pages, which counts as up)"
