#!/usr/bin/env python3
"""Draws the visual roadmap, docs/roadmap.html, from docs/ROADMAP.md.

ROADMAP.md is the roadmap (2026-11-18); this page is only a picture of it,
so it is never edited by hand. After changing ROADMAP.md, run:

    python3 -I scripts/roadmap_page.py

then republish docs/roadmap.html to the artifact linked at the top of
ROADMAP.md. Standard library only. It stops with an error if the summary
table, the step headings and the feature entries disagree, so a step or a
feature can't drop off the page unnoticed.
"""

import html
import json
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SRC = os.path.join(ROOT, "docs", "ROADMAP.md")
OUT = os.path.join(ROOT, "docs", "roadmap.html")
TEMPLATE = os.path.join(ROOT, "scripts", "roadmap_page.template.html")

ROW = re.compile(r"^\| (\d+) \| `(s\d+)` \| (.+?) \| (Done|In progress|Not started) \| (.*?) \|$")
MILESTONE = re.compile(r"^## (Milestone .+)$")
BLURB = re.compile(r"^_(.+)_$")
HEADING = re.compile(r"^### \d+\. .*\(`(s\d+)`")
FEATURE = re.compile(r"^- `(f\d+)` \*\*(.+?)\*\* \(([^)]+)\)\.\s*(.*)$")
PART = re.compile(r"^- \[([ x~-])\] (?:`([^`]+)` )?(.+)$")
PART_STATE = {"x": "done", "~": "work", " ": "todo", "-": "skip"}
PART_WORDS = {"done": "Done", "work": "In progress", "todo": "Not started", "skip": "Not planned"}
APPS_HEADING = "## Apps we integrate with"
GHOSTSHIP_HEADING = "## Ghostship, the Bottleship agent"
STATUS_CLASS = {"Done": "done", "In progress": "work", "Not started": "todo"}
PRIORITY_CLASS = {"Must have": "must", "Should have": "should", "Nice to have": "nice", "Later": "later"}


def inline(text):
    """Escapes text, then turns **bold**, `code` and bare URLs into HTML."""
    out = html.escape(text, quote=False)
    out = re.sub(r"`([^`]+)`", r"<code>\1</code>", out)
    out = re.sub(r"\*\*([^*]+)\*\*", r"<strong>\1</strong>", out)
    return re.sub(r"(https://[^\s<)]+[^\s<).,;:])", r'<a href="\1">\1</a>', out)


def table_html(rows):
    cells = [[c.strip() for c in r.strip().strip("|").split("|")] for r in rows]
    cells = [r for r in cells if not all(re.fullmatch(r":?-+:?", c) for c in r)]
    head, body = cells[0], cells[1:]
    th = "".join(f"<th>{inline(c)}</th>" for c in head)
    trs = "".join("<tr>" + "".join(f"<td>{inline(c)}</td>" for c in r) + "</tr>" for r in body)
    return f'<div class="scroll"><table class="parts"><thead><tr>{th}</tr></thead><tbody>{trs}</tbody></table></div>'


def parse_section(lines):
    """Turns one step's body into ordered blocks: ('p', text), ('table', rows), ('feature', dict)."""
    blocks, para, table = [], [], []

    def flush():
        if para:
            blocks.append(("p", " ".join(para)))
            para.clear()
        if table:
            blocks.append(("table", table[:]))
            table.clear()

    for line in lines:
        if line.strip() == "**Parts:**":
            flush()
            blocks.append(("parts", []))
        elif (m := PART.match(line)):
            flush()
            if not blocks or blocks[-1][0] != "parts":
                blocks.append(("parts", []))
            mark, pid, text = m.groups()
            blocks[-1][1].append({"state": PART_STATE[mark], "id": pid, "text": text})
        elif not line.strip():
            flush()
        elif line.startswith("|"):
            if para:
                flush()
            table.append(line)
        elif (m := FEATURE.match(line)):
            flush()
            fid, name, prio, what = m.groups()
            blocks.append(("feature", {"id": fid, "name": name, "priority": prio, "what": what, "notes": []}))
        elif line.startswith("  - ") and blocks and blocks[-1][0] == "feature":
            blocks[-1][1]["notes"].append(re.sub(r"^Notes:\s*", "", line[4:]))
        elif line.startswith("- "):
            flush()
            blocks.append(("p", line[2:]))
        else:
            para.append(line.strip())
    flush()
    return blocks


def parse(text):
    lines = text.splitlines()
    steps = {}
    for line in lines:
        if (m := ROW.match(line)):
            num, sid, title, status, feats = m.groups()
            steps[sid] = {"num": int(num), "id": sid, "title": title, "status": status,
                          "listed": [f.strip() for f in feats.split(",") if f.strip()], "blocks": []}
    milestones, current = [], None
    for line in lines:
        if (m := MILESTONE.match(line)):
            milestones.append({"name": m.group(1), "blurb": "", "ids": []})
            current = None
        elif (m := HEADING.match(line)):
            current = m.group(1)
            milestones[-1]["ids"].append(current)
            steps[current]["body"] = []
        elif current:
            steps[current]["body"].append(line)
        elif milestones and not milestones[-1]["blurb"] and (m := BLURB.match(line)):
            milestones[-1]["blurb"] = m.group(1)
    check(steps, milestones, text)
    return steps, milestones


def check(steps, milestones, text):
    placed = [sid for ms in milestones for sid in ms["ids"]]
    if sorted(placed) != sorted(steps) or [steps[s]["num"] for s in placed] != sorted(steps[s]["num"] for s in placed):
        sys.exit("roadmap_page: the summary table and the step headings disagree; fix ROADMAP.md")
    entries = sum(1 for l in text.splitlines() if l.startswith("- `f"))
    found = 0
    for s in steps.values():
        s["blocks"] = parse_section(s.pop("body"))
        ids = [b[1]["id"] for b in s["blocks"] if b[0] == "feature"]
        found += len(ids)
        missing = [f for f in s["listed"] if f not in ids]
        if missing:
            sys.exit(f"roadmap_page: step {s['num']} lists {', '.join(missing)} but has no entry for it")
    if found != entries:
        sys.exit(f"roadmap_page: read {found} of {entries} feature entries; check their format")


def parse_apps(text, heading=APPS_HEADING, sort=True):
    """A list section: its note, then every ticked or unticked line, A to Z
    unless `sort` is off (any ### headings in the section are ignored: one
    list reads better). The apps section by default; Ghostship's too."""
    lines = text.splitlines()
    try:
        start = lines.index(heading)
    except ValueError:
        return "", []
    note, apps = "", []
    for line in lines[start + 1:]:
        if line.startswith("## "):
            break
        if (m := BLURB.match(line)) and not note:
            note = m.group(1)
        elif m := PART.match(line):
            name, _, detail = m.group(3).partition(": ")
            apps.append({"state": PART_STATE[m.group(1)], "name": name, "detail": detail})
    if sort:
        apps.sort(key=lambda a: a["name"].casefold())
    return note, apps


MARK = {"done": "✓", "work": "◐", "todo": "○", "skip": "–"}


def checklist_html(items, label):
    lis = "".join(
        f'<li class="{i["state"]}"><span class="mark" aria-hidden="true">{MARK[i["state"]]}</span>'
        f'<span class="sr">{PART_WORDS[i["state"]]}: </span>'
        + '<span class="ptext">'
        + (f'<code>{html.escape(i["id"])}</code> ' if i.get("id") else "")
        + f'{inline(i["text"])}</span></li>'
        for i in items
    )
    done = sum(1 for i in items if i["state"] == "done")
    counted = sum(1 for i in items if i["state"] != "skip")
    tally = f'{done} of {counted} done' if counted else "not planned"
    return (f'<div class="partbox"><p class="parthead">{label} <span class="tally">{tally}</span></p>'
            f'<ul class="checks">{lis}</ul></div>')


def brief(text):
    """The first sentence of a note, for the compact view."""
    m = re.match(r"(.{20,}?[.!?])\s", text)
    return m.group(1) if m else text


def feature_html(f):
    pc = PRIORITY_CLASS.get(f["priority"], "later")
    notes = "".join(f"<p>{inline(n)}</p>" for n in f["notes"])
    notes = f'<div class="fnotes">{notes}</div>' if notes else ""
    return (f'<article class="feature" id="{f["id"]}"><div class="fhead"><code>{f["id"]}</code>'
            f'<h4>{inline(f["name"])}</h4><span class="prio {pc}">{html.escape(f["priority"])}</span></div>'
            f'<p class="what">{inline(f["what"])}</p>{notes}</article>')


def step_html(s, next_id):
    parts, tally = [], []
    if not any(kind == "parts" for kind, _ in s["blocks"]):
        # No parts written down: the step's features are its parts.
        state = STATUS_CLASS[s["status"]]
        items = [{"state": state, "id": f["id"], "text": f["name"]} for kind, f in s["blocks"] if kind == "feature"]
        if items:
            parts.append(checklist_html(items, "Parts"))
            tally.extend(items)
    details = []
    for kind, val in s["blocks"]:
        if kind == "parts":
            parts.append(checklist_html(val, "Parts"))
            tally.extend(val)
        elif kind == "p" and val.startswith("**Done when:**"):
            parts.append(f'<p class="note">{inline(brief(val))}</p>')
            if brief(val) != val:
                details.append(f'<p class="note">{inline(val)}</p>')
        elif kind == "p":
            details.append(f'<p class="note">{inline(val)}</p>')
        elif kind == "table":
            details.append(table_html(val))
        else:
            details.append(feature_html(val))
    if details:
        parts.append(f'<details class="more"><summary>Details and features</summary>{"".join(details)}</details>')
    nxt = ' <span class="next">Next up</span>' if s["id"] == next_id else ""
    count = ""
    if tally:
        done = sum(1 for i in tally if i["state"] == "done")
        count = f'<span class="ptally">{done} of {sum(1 for i in tally if i["state"] != "skip")} parts done</span>'
    # Unfinished steps start open, finished ones folded: the page shows where things stand.
    opened = "" if s["status"] == "Done" else " open"
    return (f'<li class="step {STATUS_CLASS[s["status"]]}" id="{s["id"]}"><details{opened}><summary>'
            f'<span class="num">{s["num"]}</span>'
            f'<span class="shead"><span class="top"><h3>{inline(s["title"])}</h3>{nxt}</span>'
            f'<span class="meta"><code>{s["id"]}</code><span class="pill">{html.escape(s["status"])}</span>{count}</span></span>'
            f'<span class="chev" aria-hidden="true"></span></summary>'
            f'<div class="body">{"".join(parts)}</div></details></li>')


APP_FILTERS = (("all", "All"), ("done", "Done"), ("work", "In progress"), ("todo", "Planned"), ("skip", "Not planned"))


def plain_list_html(note, items):
    """A ticked list in its written order, with no filter buttons."""
    lis = "".join(
        f'<li class="{a["state"]}"><span class="mark" aria-hidden="true">{MARK[a["state"]]}</span>'
        f'<span class="ptext"><span class="sr">{PART_WORDS[a["state"]]}: </span><strong>{inline(a["name"])}</strong>'
        + (f' <span class="adetail">{inline(a["detail"])}</span>' if a["detail"] else "") + "</span></li>"
        for a in items)
    return f'<p class="blurb">{inline(note)}</p><ul class="checks applist">{lis}</ul>'


def apps_html(note, apps):
    counts = {k: sum(1 for a in apps if k == "all" or a["state"] == k) for k, _ in APP_FILTERS}
    buttons = "".join(f'<button type="button" data-show="{k}" aria-pressed="{str(k == "all").lower()}">{w} {counts[k]}</button>'
                      for k, w in APP_FILTERS)
    lis = "".join(
        f'<li class="{a["state"]}"><span class="mark" aria-hidden="true">{MARK[a["state"]]}</span>'
        f'<span class="ptext"><span class="sr">{PART_WORDS[a["state"]]}: </span><strong>{inline(a["name"])}</strong>'
        + (f' <span class="adetail">{inline(a["detail"])}</span>' if a["detail"] else "") + "</span></li>"
        for a in apps)
    return (f'<p class="blurb">{inline(note)}</p><div class="appfilter" role="group" aria-label="Show">{buttons}</div>'
            f'<ul class="checks applist" id="applist">{lis}</ul>')


def render(steps, milestones, template, apps=("", []), ghostship=("", [])):
    ordered = sorted(steps.values(), key=lambda s: s["num"])
    count = {k: sum(1 for s in ordered if s["status"] == k) for k in STATUS_CLASS}
    nxt = next((s for s in ordered if s["status"] != "Done"), None)
    bar = "".join(f'<span class="seg {STATUS_CLASS[k]}" style="flex-grow:{count[k]}"></span>' for k in STATUS_CLASS if count[k])
    sections = []
    for ms in milestones:
        done = sum(1 for i in ms["ids"] if steps[i]["status"] == "Done")
        items = "".join(step_html(steps[i], nxt["id"] if nxt else None) for i in ms["ids"])
        opened = "" if done == len(ms["ids"]) else " open"
        sections.append(f'<section class="ms"><details{opened}><summary><h2>{html.escape(ms["name"])}</h2>'
                        f'<span class="tally">{done} of {len(ms["ids"])} done</span><span class="chev" aria-hidden="true"></span></summary>'
                        f'<p class="blurb">{html.escape(ms["blurb"])}</p><ol class="steps">{items}</ol></details></section>')
    rows = []
    for s in ordered:
        for kind, f in s["blocks"]:
            if kind == "feature":
                rows.append(f'<tr data-prio="{PRIORITY_CLASS.get(f["priority"], "later")}"><td><a href="#{f["id"]}"><code>{f["id"]}</code></a></td>'
                            f'<td>{inline(f["name"])}</td><td><span class="prio {PRIORITY_CLASS.get(f["priority"], "later")}">{html.escape(f["priority"])}</span></td>'
                            f'<td class="n">{s["num"]}</td><td>{inline(s["title"])}</td>'
                            f'<td><span class="pill {STATUS_CLASS[s["status"]]}">{html.escape(s["status"])}</span></td></tr>')
    summary = (f'<strong>{count["Done"]} of {len(ordered)}</strong> steps done, {count["In progress"]} in progress, '
               f'{len(rows)} features.' + (f' First not done: step {nxt["num"]}, {html.escape(nxt["title"])}.' if nxt else ""))
    fill = {"SUMMARY": summary, "BAR": bar, "DONE": str(count["Done"]), "WORK": str(count["In progress"]),
            "TODO": str(count["Not started"]), "SECTIONS": "\n".join(sections), "FEATURE_ROWS": "\n".join(rows),
            "FEATURE_COUNT": str(len(rows)),
            "APPS": apps_html(*apps),
            "GHOSTSHIP": plain_list_html(*ghostship),
            "GHOSTSHIP_COUNT": f'{sum(1 for a in ghostship[1] if a["state"] == "done")} of {len(ghostship[1])}',
            "APP_COUNT": f'{sum(1 for a in apps[1] if a["state"] == "done")} of {sum(1 for a in apps[1] if a["state"] != "skip")}'}
    for k, v in fill.items():
        template = template.replace("{{" + k + "}}", v)
    return template, len(rows)


def main():
    with open(SRC, encoding="utf-8") as f:
        text = f.read()
    steps, milestones = parse(text)
    apps = parse_apps(text)
    ghostship = parse_apps(text, GHOSTSHIP_HEADING, sort=False)
    with open(TEMPLATE, encoding="utf-8") as f:
        page, n = render(steps, milestones, f.read(), apps, ghostship)
    with open(OUT, "w", encoding="utf-8") as f:
        f.write(page)
    print(f"wrote {os.path.relpath(OUT, ROOT)}: {len(steps)} steps, {n} features, {len(milestones)} milestones")


if __name__ == "__main__":
    main()
