#!/usr/bin/env python3
"""RETIRED (2026-11-18): docs/ROADMAP.md is now edited by hand; this script is kept
only for history.

Writes docs/ROADMAP.md from an export of the live feature list and roadmap.

The live page ((private page, not published)) is the
copy people edit, but only the owner's account can open it. docs/ROADMAP.md is the
copy every agent and person can read, whatever account they use.

To refresh it, an agent that can open the live page exports its database
(ArtifactData "list" with out_dir, for the collections "steps" and
"features"), then runs:

    python3 -I scripts/roadmap.py <export folder> > docs/ROADMAP.md

The export folder holds steps/<id>.json and features/<id>.json.
"""

import glob
import json
import os
import sys

MILESTONES = [
    ("M0", "0. Foundations", "Groundwork; nothing for users to see yet"),
    ("M1", "1. Homelab core", "A homelabber can replace a basic Organizr setup"),
    ("M2", "2. More ways in", "Email, Jellyfin, Plex and other logins, invites"),
    ("M3", "3. Make it yours", "Site polish, the Bottleship name, themes, plugins, edge security, integrations, forms, publishing, the API, code plugins, onboarding"),
    ("M4", "4. Running it for real", "Alerts, passkeys, uptime and status page, languages, Homepage import, Cloudflare, the agent"),
    ("M5", "5. Release", "Raspberry Pi, finishing touches, alpha, beta, then Bottleship goes public as the last step"),
    ("Later", "Later", "Optional extras after the release"),
]
ORDER = [m[0] for m in MILESTONES]


def load(folder, kind):
    items = []
    for path in sorted(glob.glob(os.path.join(folder, kind, "*.json"))):
        with open(path, encoding="utf-8") as f:
            doc = json.load(f)
        doc = doc.get("data", doc)
        doc["id"] = os.path.basename(path)[: -len(".json")]
        items.append(doc)
    return items


def one_line(text):
    return " ".join((text or "").split())


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    folder = sys.argv[1]
    steps = load(folder, "steps")
    features = {f["id"]: f for f in load(folder, "features")}
    steps.sort(key=lambda s: (
        ORDER.index(s.get("milestone")) if s.get("milestone") in ORDER else len(ORDER),
        s.get("order", 0),
    ))
    in_step = {fid for s in steps for fid in s.get("features", [])}

    out = []
    w = out.append
    w("# Bottleship roadmap")
    w("")
    w("A copy of the live feature list and roadmap, for every agent and person, whatever")
    w("account they use. **The live page is the one people edit:**")
    w("(private page, not published) (only the owner's account can open it).")
    w("Whoever changes the live page refreshes this copy (see `scripts/roadmap.py`).")
    w("Don't edit this file by hand: the next refresh replaces it.")
    w("")
    w("Step numbers are positions on the roadmap and change when steps are reordered. The")
    w("step ids (`s12`) and feature ids (`f47`) never change: use those in code and commits.")
    w("")
    done = sum(1 for s in steps if s.get("status") == "Done")
    going = [s for s in steps if s.get("status") == "In progress"]
    nxt = next((s for s in steps if s.get("status") != "Done"), None)
    w(f"**Where it stands:** {done} of {len(steps)} steps done, {len(going)} in progress.")
    if nxt:
        num = steps.index(nxt) + 1
        w(f"The first step not done is step {num}, {nxt.get('title')} (`{nxt['id']}`).")
    w("")
    w("| # | Id | Step | Status | Features |")
    w("|---|----|------|--------|----------|")
    for i, s in enumerate(steps, 1):
        feats = ", ".join(s.get("features", []))
        w(f"| {i} | `{s['id']}` | {s.get('title', '')} | {s.get('status', 'Not started')} | {feats} |")
    w("")

    for mid, label, goal in MILESTONES:
        inside = [s for s in steps if s.get("milestone", "Later") == mid]
        if not inside:
            continue
        w(f"## Milestone {label}")
        w("")
        w(f"_{goal}._")
        w("")
        for s in inside:
            num = steps.index(s) + 1
            w(f"### {num}. {s.get('title', '')} (`{s['id']}`, {s.get('status', 'Not started')})")
            w("")
            if s.get("doneWhen"):
                w(f"**Done when:** {one_line(s['doneWhen'])}")
                w("")
            if s.get("why"):
                w(f"**Why here:** {one_line(s['why'])}")
                w("")
            for fid in s.get("features", []):
                f = features.get(fid)
                if not f:
                    w(f"- `{fid}`: not on the feature list")
                    continue
                w(f"- `{fid}` **{f.get('name', '')}** ({f.get('action', 'Undecided')}). {one_line(f.get('what'))}")
                if f.get("notes"):
                    w(f"  - Notes: {one_line(f['notes'])}")
            w("")

    loose = [f for fid, f in sorted(features.items()) if fid not in in_step]
    if loose:
        w("## Features not in any step")
        w("")
        for f in loose:
            w(f"- `{f['id']}` **{f.get('name', '')}** ({f.get('action', 'Undecided')}). {one_line(f.get('what'))}")
        w("")
    sys.stdout.write("\n".join(out))


if __name__ == "__main__":
    main()
