"""The invented household in the theme pictures on Appearance: apps, a
dashboard and what its connected apps last said, written straight into a
throwaway Bottleship's database. Used by theme-previews.sh and .mjs:

  icons <repository top> <icons database>
      Makes sure the app icons are at hand: checks the database given, or
      makes it by fetching them from the icon library, at the version
      Bottleship pins (SELFHST_REF).
  fill <database> <icons database> <theme> <colour set, or "">
      Empties the dashboards, fills one again and puts the site in that theme.

`fill` deletes dashboards, so it only takes a database whose one account is
the script's own. The pictures the downloadable themes come with show the
same dashboard: change the data there too.
"""

import datetime
import json
import pathlib
import re
import sqlite3
import sys
import time
import urllib.request

# The account theme-previews.mjs makes, shown in the header of the pictures.
PERSON = "Sam"
# The largest icon Bottleship itself takes.
MOST_ICON_BYTES = 256 * 1024
# No app answers here, so what is written below stays as written.
NOWHERE = "http://127.0.0.1:9"
DAY = 86400

LEFT = [
    ("Jellyfin", "jellyfin"),
    ("Seerr", "seerr"),
    ("NZBGet", "nzbget"),
    ("qBittorrent", "qbittorrent"),
    ("Sonarr", "sonarr"),
    ("Radarr", "radarr"),
    ("Lidarr", "lidarr"),
    ("Readarr", "readarr"),
    ("Prowlarr", "prowlarr"),
]
RIGHT = [
    ("Home Assistant", "home-assistant"),
    ("Uptime Kuma", "uptime-kuma"),
    ("Beszel", "beszel"),
    ("Tracearr", "tracearr"),
    ("Pixelfin", "pixelfin"),
    ("Grimoire", "grimoire-ttrpg"),
    ("DumbBudget", "dumbbudget"),
    ("Kapowarr", "kapowarr"),
    ("Immich", "immich"),
]
CONNECTIONS = {
    1: ("sonarr", "Sonarr"),
    2: ("radarr", "Radarr"),
    3: ("lidarr", "Lidarr"),
    4: ("jellyfin", "Jellyfin"),
    5: ("airquality", "Harbour Town"),
    6: ("qbittorrent", "qBittorrent"),
    7: ("nzbget", "NZBGet"),
}


def line(main, sub="", at=None, look="plain", bar=None, cells=(), picture=None, graph=()):
    """One line of what a connected app said, as Bottleship keeps it."""
    return {
        "at": at,
        "bar": bar,
        "cells": [list(cell) for cell in cells],
        "code": None,
        "from": None,
        "graph": list(graph),
        "graph_label": None,
        "heading": None,
        "link": None,
        "look": look,
        "main": main,
        "picture": picture,
        "shared": None,
        "sub": sub,
        "total": False,
    }


def download(name, percent, size, speed, left, state="Downloading"):
    return line(
        name,
        f"{state} · ↓ {speed} · {size}",
        look="bar",
        bar=[int(percent * 1e7), int(1e9)],
        cells=[["State", state], ["Down", speed], ["Up", "0 B/s"], ["Left", left], ["Size", size]],
    )


def playing(title, who, where, watched, picture):
    return line(
        title,
        f"{who} · {where} · {watched}",
        picture=picture,
        cells=[["User", who], ["Player", where], ["Watched", watched], ["State", "Playing"]],
    )


def reads(now):
    """What each connection last said, by its number and view. The calendar
    counts from today, so it looks the same on whatever day it is taken."""
    midnight = int(datetime.datetime.now().replace(hour=0, minute=0, second=0, microsecond=0).timestamp())

    def day(days, hour):
        return midnight + days * DAY + hour * 3600

    latest = [
        ("The Long Orchard (2025)", "Movie", 3, "orchard"),
        ("Station Nine", "Series", 9, "station"),
        ("Paper Moons (2024)", "Movie", 26, "moons"),
        ("The Lighthouse Keepers", "Series", 31, "light"),
        ("Copper Sky (2025)", "Movie", 50, "copper"),
        ("Bread & Thunder", "Series", 74, "bread"),
        ("Night Ferry", "Series", 98, "night"),
    ]
    return {
        (1, ""): [
            line("The Lighthouse Keepers", "S03E05 · Fog Signal", day(1, 20)),
            line("Station Nine", "S01E08 · Airlock", day(3, 21)),
            line("Bread & Thunder", "S02E04 · Proving Time", day(6, 19)),
            line("The Lighthouse Keepers", "S03E06 · Low Tide", day(8, 20)),
            line("Station Nine", "S01E09 · Drift", day(10, 21)),
        ],
        (2, ""): [
            line("Paper Moons (2026)", "", day(2, 0)),
            line("The Long Orchard (2026)", "", day(7, 0)),
        ],
        (3, ""): [line("Tin Roof Choir", "Slow Weather", day(5, 0))],
        (1, "missing"): [
            line("Station Nine", "S01E07 · Cold Start", day(-2, 21), "past"),
            line("Bread & Thunder", "S02E03 · Second Rise", day(-4, 19), "past"),
            line("Night Ferry", "S04E10 · The Crossing", day(-9, 20), "past"),
            line("Night Ferry", "S04E09 · Harbour Lights", day(-16, 20), "past"),
        ],
        (2, "missing"): [
            line("A Map of Quiet Places (2026)"),
            line("Copper Sky (2025)"),
            line("The Clockmaker’s Garden (2026)"),
        ],
        (1, "queue"): [],
        (2, "queue"): [],
        (4, ""): [
            playing("Night Ferry S04E08: Slack Water", "Robin", "Living room", "62%", "/p/night"),
            playing("Copper Sky", "Alex", "Tablet", "18%", "/p/copper"),
        ],
        (4, "latest"): [
            line(title, kind, now - hours * 3600, "past", picture="/p/" + picture)
            for title, kind, hours, picture in latest
        ],
        (5, "aqi"): [
            line(
                "38",
                "US AQI · Good",
                look="number",
                graph=[31, 30, 29, 29, 30, 32, 35, 38, 41, 43, 44, 43, 42, 40, 39, 38, 37, 38, 40, 41, 40, 39, 38, 38],
            )
        ],
        (5, "uv"): [line("UV index 2", "Low")],
        (5, "pollutants"): [
            line("PM2.5 6 μg/m³"),
            line("PM10 11 μg/m³"),
            line("Ozone 52 μg/m³"),
            line("NO₂ 9 μg/m³"),
        ],
        (5, "pollen"): [line("Birch pollen 3 grains/m³"), line("Grass pollen 8 grains/m³")],
        (6, "downloads"): [
            download("ubuntu-26.10-desktop-amd64.iso", 64, "6.1 GB", "18.4 MB/s", "2 min"),
            download("debian-13.7.0-amd64-netinst.iso", 100, "756 MB", "0 B/s", "", "Seeding"),
            download("fedora-workstation-45-x86_64.iso", 27, "2.6 GB", "9.2 MB/s", "4 min"),
        ],
        (7, "downloads"): [
            download("linuxmint-23-cinnamon-64bit.iso", 81, "2.9 GB", "31.0 MB/s", "1 min"),
            download("archlinux-2026.12.01-x86_64.iso", 0, "1.2 GB", "0 B/s", "", "Queued"),
        ],
    }


def read_only(path):
    return sqlite3.connect(pathlib.Path(path).resolve().as_uri() + "?mode=ro", uri=True)


def slugs():
    return [slug for _, slug in LEFT + RIGHT]


def fetch(slug, ref):
    address = f"https://cdn.jsdelivr.net/gh/selfhst/icons@{ref}/webp/{slug}.webp"
    request = urllib.request.Request(address, headers={"User-Agent": "theme-previews"})
    try:
        with urllib.request.urlopen(request, timeout=30) as answer:
            data = answer.read(MOST_ICON_BYTES + 1)
    except OSError as problem:
        sys.exit(
            f"Couldn't fetch the app icon {slug} ({problem}). The pictures need the internet "
            "for their icons, or a database that has them: ICONS_DB=<path>."
        )
    if len(data) > MOST_ICON_BYTES or data[:4] != b"RIFF" or data[8:12] != b"WEBP":
        sys.exit(f"{address} didn't give a WebP picture of 256 KB or less.")
    return data


def icons(top, path):
    if pathlib.Path(path).exists():
        kept = read_only(path)
        there = {slug for (slug,) in kept.execute("SELECT slug FROM icons")}
        missing = [slug for slug in slugs() if slug not in there]
        if missing:
            sys.exit(f"{path} has no icon for: {', '.join(missing)}")
        return
    source = pathlib.Path(top, "src", "icons", "mod.rs").read_text(encoding="utf-8")
    found = re.search(r'SELFHST_REF: &str = "([0-9a-f]{40})"', source)
    if not found:
        sys.exit("SELFHST_REF isn't in src/icons/mod.rs as this script reads it.")
    # All of them first, so a stop leaves no half-filled file.
    fetched = [(slug, "image/webp", fetch(slug, found[1])) for slug in slugs()]
    kept = sqlite3.connect(path)
    with kept:
        kept.execute("CREATE TABLE icons (slug TEXT PRIMARY KEY, content_type TEXT, data BLOB)")
        kept.executemany("INSERT INTO icons VALUES (?, ?, ?)", fetched)
    kept.close()


def fill(database, icon_database, theme, colour_set):
    source = read_only(icon_database)
    now = int(time.time())
    db = sqlite3.connect(database, timeout=20)
    db.execute("PRAGMA foreign_keys = ON")
    with db:
        if db.execute("SELECT username FROM accounts").fetchall() != [(PERSON,)]:
            sys.exit(f"{database} isn't the pictures' throwaway database. Nothing was changed.")
        # No alerts, so the bell carries no number. Deleting a dashboard takes
        # its layouts, tabs and items with it.
        for table in ("notifications", "board_apps", "app_connections", "dashboards"):
            db.execute(f"DELETE FROM {table}")
        db.execute(
            "INSERT INTO dashboards (id, name, position, visibility, min_rank, home_only,"
            " created_at, hub_site_id, slug)"
            " VALUES (1, 'Home', 0, 'signed_in', 'user', 0, ?, 1, 'home')",
            (now,),
        )
        db.executemany(
            "INSERT INTO board_layouts (id, dashboard_id, name, role, breakpoint, columns, from_base)"
            " VALUES (?, 1, ?, ?, ?, ?, ?)",
            [(1, "Mobile", "mobile", 0, 3, 1), (2, "Base", "base", 768, 24, 0)],
        )
        db.execute(
            "INSERT INTO board_sections (id, dashboard_id, kind, name, position)"
            " VALUES (1, 1, 'tab', 'Home', 0)"
        )
        for slug in slugs():
            kind, data = source.execute(
                "SELECT content_type, data FROM icons WHERE slug = ?", (slug,)
            ).fetchone()
            db.execute(
                "INSERT OR IGNORE INTO icons (source, slug, content_type, data, added_at)"
                " VALUES ('selfhst', ?, ?, ?, ?)",
                (slug, kind, data, now),
            )
        for number, (kind, name) in CONNECTIONS.items():
            db.execute(
                "INSERT INTO app_connections (id, name, kind, address, created_at)"
                " VALUES (?, ?, ?, ?, ?)",
                (number, name, kind, NOWHERE, now),
            )
        for (number, view), lines in reads(now).items():
            db.execute(
                "INSERT INTO connection_reads (connection_id, view, kind, address, result, fetched_at)"
                " VALUES (?, ?, ?, ?, ?, ?)",
                (number, view, CONNECTIONS[number][0], NOWHERE, json.dumps({"lines": lines}), now),
            )
        dashboard(db, now)
        db.execute(
            "UPDATE site_looks SET theme = ?, colour_set = NULLIF(?, ''), version = version + 1"
            " WHERE hub_site_id = 1 AND id = 1",
            (theme, colour_set),
        )
    db.close()


def dashboard(db, now):
    def put(kind, title, x, y, width, height, options=None, app=None, icon=None, body=""):
        up = 1 if app else None
        item = db.execute(
            "INSERT INTO tiles (dashboard_id, kind, title, body, icon, options, board_app_id,"
            " up, checked_at, width, height) VALUES (1, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            (kind, title, body, icon, json.dumps(options or {}), app, up, now if up else None, width, height),
        )
        db.execute(
            "INSERT INTO board_item_places (tile_id, layout_id, section_id, x, y, w, h)"
            " VALUES (?, 2, 1, ?, ?, ?, ?)",
            (item.lastrowid, x, y, width, height),
        )

    for x, column in ((0, LEFT), (23, RIGHT)):
        for y, (title, slug) in enumerate(column):
            app = db.execute(
                "INSERT INTO board_apps (name, icon, address, up, status_code, ms, checked_at, created_at)"
                " VALUES (?, ?, '', 1, 200, ?, ?, ?)",
                (title, "selfhst:" + slug, 14 + y * 5, now, now),
            ).lastrowid
            put("app", title, x, y, 1, 1, {"showTitle": False}, app=app, icon="selfhst:" + slug)
    put("clock", "", 1, 0, 4, 2)
    put(
        "note", "This week", 1, 2, 4, 4,
        body="**Film night** is on Saturday at eight.\n\n- [x] Water the plants\n- [ ] Back up the photos",
    )
    put(
        "airquality", "", 1, 6, 4, 5,
        {"aqiStandard": "auto", "connections": [5], "showPollen": True, "showPollutants": True, "showUv": True},
    )
    put(
        "mediamissing", "", 5, 0, 7, 6,
        {"connections": [1, 2], "pageSize": "10", "showMissing": True, "showQueued": True},
    )
    put("calendar", "", 12, 0, 6, 6, {"connections": [1, 2, 3]})
    put("mediaserver", "", 18, 0, 5, 4, {"connections": [4], "face": "rich"})
    put("latest", "", 18, 4, 5, 7, {"connections": [4], "face": "rich"})
    put(
        "downloads", "", 5, 6, 13, 5,
        {"connections": [6, 7], "limitPerIntegration": 50, "showCompleted": True, "face": "table"},
    )


if __name__ == "__main__":
    command = {"icons": icons, "fill": fill}.get(sys.argv[1] if len(sys.argv) > 1 else "")
    if command is None:
        sys.exit(__doc__)
    command(*sys.argv[2:])
