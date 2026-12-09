#!/bin/sh
# Fails if Bottleship's code, pages, themes, integrations, library, scripts or
# docs link or load a Google service (#465, 2026-12-03: no Google in
# Bottleship). Plans and research under docs/plans are history and are left
# out, and so is this file, and the list of trackers Bottleship warns admins
# about (src/sites/trackers.rs names them to warn against them). Run from the
# repository's top; CI runs it with the quick checks.
set -eu
pattern='fonts\.googleapis\.com|gstatic\.com|googletagmanager|google-analytics|recaptcha'
found=$(grep -rniE "$pattern" src static themes integrations library scripts docs \
  --exclude-dir=plans --exclude=no-google.sh --exclude=trackers.rs 2>/dev/null || true)
if [ -n "$found" ]; then
  echo "Google services found (see AGENTS.md, \"No Google\"):"
  echo "$found"
  exit 1
fi
echo "No Google services: OK"
