#!/usr/bin/env python3
"""Bottleship code plugins on a small board: how long a call takes against the 2-second limit.

    python3 -I scripts/pi/plugin-timing.py <port> <container> [--warm-calls 5] [--results DIR]
                                          [--no-hostile]

Against a Bottleship with EMPTY data on this machine's <port>, running in <container> (it is
restarted once, so start a throwaway one, as run-checks.sh does):

1. makes the admin with two-factor and signs in (as load-test.py does),
2. turns on Settings, Plugins, "Allow unsigned code plugins",
3. uploads the friendly test plugin (tests/data/plugins/friendly.wasm, a guestbook), timing the
   check (Bottleship compiles the program there), installs it, and makes its Guestbook,
4. makes a page open to everyone with `{{plugin friendly/latest}}` on it, and a page without,
5. restarts the container, so nothing is compiled or kept, and times, as a visitor:
   - the first view of the page with the block (Wasmtime compiles the plugin, then calls it),
   - views while the block is kept (30 s), which call no plugin,
   - views after the block's 30 s ran out (a call to an already compiled plugin),
   and works out the time per call: a view that called the plugin minus the kept views next to it,
6. unless --no-hostile: installs the hostile test plugin, whose `on_event` runs for ever, has
   someone join with an invite (the member_joined event), and times until its log says it was
   stopped, while the page keeps being viewed.

Memory is recorded with memory-watch.sh in the background: one watch until the restart, one after.
Prints a summary and saves plugin-timing.json (and the memory CSVs) in the results folder.
Uses only Python's standard library.
"""
import argparse
import html
import importlib.util
import io
import json
import os
import re
import shutil
import statistics
import subprocess
import sys
import time
import uuid
import zipfile

# Podman unless BOTTLESHIP_ENGINE says docker; scripts/pi/engine.sh picks the same way.
ENGINE = os.environ.get("BOTTLESHIP_ENGINE") or ("podman" if shutil.which("podman") else "docker")

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))


def load_test_module():
    spec = importlib.util.spec_from_file_location("load_test", os.path.join(HERE, "load-test.py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


lt = load_test_module()
expect, hidden, Browser = lt.expect, lt.hidden, lt.Browser

BLOCK_SECONDS = 30  # src/codeplugins/mod.rs BLOCK_SECONDS: how long a drawn block is kept.
CALL_SECONDS = 2  # src/codeplugins/mod.rs CALL_SECONDS: the limit under test.
KEPT_VIEWS = 5  # Views while the block is kept, next to each view that calls the plugin.
PAGE = "plugin-timing"
BASELINE = "plugin-timing-baseline"
SHAPE = {"name": "Guestbook", "fields": [{"key": "name", "label": "Name", "kind": "text"}],
         "block": {"list": {"fields": ["name"]}}}
JOINER = "Robin"
JOINER_PASSWORD = "a member's password, long enough"


def plugin_zip(key, code, wasm_file, shape):
    """A plugin's zip, as tests/codeplugins.rs builds its files (manifest(), SHAPE)."""
    manifest = {"format": 1, "interface": 1, "key": key, "name": key, "version": "1.0.0",
                "code": code}
    with open(os.path.join(REPO, "tests", "data", "plugins", wasm_file), "rb") as wasm:
        program = wasm.read()
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as plugin:
        plugin.writestr("plugin.json", json.dumps(manifest))
        plugin.writestr("plugin.wasm", program)
        if shape:
            plugin.writestr("collections/guestbook.json", json.dumps(SHAPE))
    return out.getvalue()


def send_multipart(browser, path, fields, files=()):
    """A multipart form (file uploads, the page editor), with the browser's cookie."""
    boundary = uuid.uuid4().hex
    parts = []
    for name, value in fields.items():
        parts.append(f'--{boundary}\r\nContent-Disposition: form-data; name="{name}"\r\n\r\n'
                     .encode() + value.encode() + b"\r\n")
    for name, file_name, kind, data in files:
        parts.append(f'--{boundary}\r\nContent-Disposition: form-data; name="{name}"; '
                     f'filename="{file_name}"\r\nContent-Type: {kind}\r\n\r\n'.encode()
                     + data + b"\r\n")
    body = b"".join(parts) + f"--{boundary}--\r\n".encode()
    headers = {"Host": lt.HOST, "Sec-Fetch-Site": "same-origin",
               "Content-Type": f"multipart/form-data; boundary={boundary}"}
    if browser.cookie:
        headers["Cookie"] = browser.cookie
    connection = lt.http.client.HTTPConnection("127.0.0.1", browser.port, timeout=600)
    try:
        connection.request("POST", path, body=body, headers=headers)
        answer = connection.getresponse()
        text = answer.read().decode("utf-8", "replace")
        return answer.status, answer.getheader("Location", ""), text
    finally:
        connection.close()


def visible(page):
    """A page's words, without its tags, for finding a log line."""
    return html.unescape(" ".join(re.sub(r"<[^>]+>", " ", page).split()))


def allow_unsigned(admin):
    status, where, _ = admin.post("/admin/plugins/unsigned",
                                  {"on": "1", "confirm_it_is_you": lt.PASSWORD})
    expect("allowing unsigned code plugins", status, 303)
    if "unsigned_on" not in where:
        sys.exit(f"FAIL: allowing unsigned code plugins went to {where}")


def check_and_install(admin, key, zip_bytes):
    """Upload (Bottleship checks and compiles it), then Install. Returns the check's seconds."""
    status, _, page = admin.post("/admin/plugins/confirm", {"confirm_it_is_you": lt.PASSWORD})
    expect("confirm it's you before the upload", status, 303)
    started = time.monotonic()
    status, _, page = send_multipart(admin, "/admin/plugins", {},
                                     [("plugin", f"{key}.zip", "application/zip", zip_bytes)])
    checked = time.monotonic() - started
    expect(f"checking the {key} plugin", status, 200)
    if 'action="/admin/plugins/install"' not in page:
        sys.exit(f"FAIL: the {key} plugin was refused: {visible(page)[:400]}")
    status, where, _ = admin.post("/admin/plugins/install", {"code": hidden(page, "code")})
    expect(f"installing the {key} plugin", status, 303)
    if "installed" not in where:
        sys.exit(f"FAIL: installing the {key} plugin went to {where}")
    status, _, page = admin.get("/admin/plugins")
    expect("the plugins page", status, 200)
    if f"<code>{key}</code>" not in page:
        sys.exit(f"FAIL: the {key} plugin isn't on the plugins page")
    return checked


def make_guestbook(admin):
    status, where, page = admin.post("/admin/collections",
                                     {"name": "Guestbook", "shape": "friendly/guestbook"})
    expect("making the Guestbook", status, 303)
    if "made" not in where:
        sys.exit(f"FAIL: making the Guestbook went to {where}: {visible(page)[:300]}")


def make_page(admin, title, slug, body):
    status, where, _ = admin.post("/admin/pages", {"template": "blank", "title": title})
    expect(f"making the page {title!r}", status, 303)
    found = re.search(r"[?&]id=(\d+)", where)
    if not found:
        sys.exit(f"FAIL: making a page went to {where}")
    status, where, page = send_multipart(admin, "/admin/page", {
        "id": found.group(1), "title": title, "slug": slug, "body": body, "layout": "plain",
        "access": "everyone", "description": ""})
    expect(f"saving the page {title!r}", status, 303)
    if "saved" not in where:
        sys.exit(f"FAIL: saving the page went to {where}: {visible(page)[:300]}")


def view(port, slug, wanted=None):
    """One visitor's view of a page, timed in milliseconds."""
    started = time.monotonic()
    status, _, page = Browser(port).get(f"/p/{slug}")
    took = (time.monotonic() - started) * 1000
    expect(f"viewing /p/{slug}", status, 200)
    if wanted and wanted not in page:
        sys.exit(f"FAIL: /p/{slug} doesn't show {wanted!r}: {visible(page)[:400]}")
    return round(took, 1)


def kept_views(port):
    return [view(port, PAGE, "Guestbook (latest)") for _ in range(KEPT_VIEWS)]


def restart(container):
    done = subprocess.run([ENGINE, "restart", container], capture_output=True, text=True)
    if done.returncode != 0:
        sys.exit(f"FAIL: restarting {container}: {done.stderr.strip()}")
    deadline = time.monotonic() + 120
    while time.monotonic() < deadline:
        check = subprocess.run([ENGINE, "exec", container, "bottleship", "healthcheck"],
                               capture_output=True, text=True)
        if check.stdout.strip() == "ok":
            return
        time.sleep(1)
    sys.exit("FAIL: Bottleship didn't answer within 2 minutes of the restart")


class MemoryWatch:
    """memory-watch.sh in the background; TERM makes it write its summary."""

    def __init__(self, container, csv):
        self.csv = csv
        self.log = open(csv.replace(".csv", "-live.txt"), "w", encoding="utf-8")
        self.process = subprocess.Popen([os.path.join(HERE, "memory-watch.sh"), container, csv],
                                        stdout=self.log, stderr=subprocess.STDOUT)
        time.sleep(2)  # Its first sample, before anything happens.

    def stop(self):
        if self.process.poll() is None:
            self.process.terminate()
        self.process.wait(timeout=30)
        self.log.close()
        try:
            with open(self.csv.replace(".csv", "-summary.txt"), encoding="utf-8") as summary:
                text = summary.read()
        except OSError:
            return {"summary": "no summary written"}
        peak = re.search(r"Bottleship's peak:\s+(\d+) MB", text)
        lowest = re.search(r"Lowest free \(available\):\s+(\d+) MB", text)
        verdict = [line for line in text.splitlines() if line[:4] in ("PASS", "WARN", "FAIL")]
        return {"peak_mb": int(peak.group(1)) if peak else None,
                "lowest_free_mb": int(lowest.group(1)) if lowest else None,
                "verdict": verdict[0] if verdict else "none"}


def signed_in_admin(port, admin, secret, used_at):
    """The admin's session after the restart (sessions are kept in the database)."""
    status, _, _ = admin.get("/admin/plugins")
    if status == 200:
        return admin
    lt.wait_for_a_new_code(used_at)
    return lt.sign_in(port, secret)


def time_calls(port, warm_calls):
    """After the restart: the first call (compile and call), then calls after the block expired."""
    results = {}
    results["baseline_view_ms"] = [view(port, BASELINE) for _ in range(3)]
    first = view(port, PAGE, "Guestbook (latest)")
    kept = kept_views(port)
    results["first_view_ms"] = first
    results["first_kept_views_ms"] = kept
    results["first_call_ms"] = round(first - statistics.median(kept), 1)
    print(f"   first view (compile + call): {first} ms; kept views {kept} ms", flush=True)
    warm = []
    for number in range(1, warm_calls + 1):
        time.sleep(BLOCK_SECONDS + 1.5)
        called = view(port, PAGE, "Guestbook (latest)")
        kept = kept_views(port)
        per_call = round(called - statistics.median(kept), 1)
        warm.append({"view_ms": called, "kept_views_ms": kept, "per_call_ms": per_call})
        print(f"   warm call {number}: view {called} ms, kept median "
              f"{statistics.median(kept)} ms, per call {per_call} ms", flush=True)
    results["warm"] = warm
    per_calls = [one["per_call_ms"] for one in warm]
    all_kept = [ms for one in warm for ms in one["kept_views_ms"]]
    results["warm_per_call_ms"] = {"median": statistics.median(per_calls), "max": max(per_calls),
                                   "min": min(per_calls)}
    results["kept_view_ms"] = {"median": statistics.median(all_kept), "max": max(all_kept)}
    return results


def make_invite_code(admin):
    status, _, page = admin.post("/admin/invites", {"days": "1", "uses": "1",
                                                    "confirm_it_is_you": lt.PASSWORD})
    expect("making an invite", status, 200)
    found = re.search(r"[?&]code=([A-Za-z0-9_-]+)", html.unescape(page))
    if not found:
        sys.exit(f"FAIL: no invite link on the page: {visible(page)[:300]}")
    return found.group(1)


def log_has(admin, words):
    status, _, page = admin.get("/admin/plugins")
    expect("the plugins page", status, 200)
    return words in visible(page)


def hostile_run(port, admin):
    """The hostile plugin hears member_joined and spins: how long until it's stopped."""
    results = {}
    checked = check_and_install(admin, "hostile", plugin_zip(
        "hostile", {"hears": ["member_joined"], "blocks": ["evil"]}, "hostile.wasm", False))
    results["check_s"] = round(checked, 2)
    print(f"   hostile plugin checked (compiled) in {results['check_s']} s", flush=True)
    code = make_invite_code(admin)
    started = time.monotonic()
    status, where, page = Browser(port).post("/join", {
        "code": code, "username": JOINER, "password": JOINER_PASSWORD,
        "password_again": JOINER_PASSWORD})
    joined = time.monotonic()
    expect("joining with the invite", status, 303)
    results["join_s"] = round(joined - started, 2)
    # Views while it spins: the friendly plugin's block was dropped (it heard the event too), so
    # the first of these calls it while the hostile one holds a place to run.
    views, friendly_at, hostile_at = [], None, None
    deadline = joined + 30
    while time.monotonic() < deadline and hostile_at is None:
        views.append(view(port, PAGE, "Guestbook (latest)"))
        now = time.monotonic() - joined
        if friendly_at is None and log_has(admin, f"added {JOINER}"):
            friendly_at = round(now, 2)
        if log_has(admin, "on_event:"):
            hostile_at = round(time.monotonic() - joined, 2)
        time.sleep(0.1)
    results["views_while_spinning_ms"] = views
    results["friendly_logged_after_s"] = friendly_at
    results["hostile_stopped_logged_after_s"] = hostile_at
    status, _, page = admin.get("/admin/plugins")
    lines = re.findall(r"(on_event:[^<]*)", html.unescape(page))
    results["hostile_log"] = sorted(set(line.strip() for line in lines))
    if hostile_at is None:
        sys.exit("FAIL: the hostile plugin's log says nothing 30 s after the join")
    print(f"   join answered in {results['join_s']} s; friendly logged after {friendly_at} s; "
          f"hostile stopped and logged after {hostile_at} s: {results['hostile_log']}", flush=True)
    print(f"   page views while it spun: {views} ms", flush=True)
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("port", type=int)
    parser.add_argument("container")
    parser.add_argument("--warm-calls", type=int, default=5)
    parser.add_argument("--results", default=os.path.expanduser("~/bottleship-pi-results"))
    parser.add_argument("--no-hostile", action="store_true")
    args = parser.parse_args()
    os.makedirs(args.results, exist_ok=True)
    out = {"block_seconds": BLOCK_SECONDS, "call_limit_s": CALL_SECONDS}

    watch = MemoryWatch(args.container, os.path.join(args.results, "memory-plugin-setup.csv"))
    try:
        print("1. The admin, with two-factor", flush=True)
        secret, used_at = lt.make_admin_with_two_factor(args.port)
        lt.wait_for_a_new_code(used_at)
        admin = lt.sign_in(args.port, secret)
        used_at = time.time()
        print("2. Allow unsigned code plugins", flush=True)
        allow_unsigned(admin)
        print("3. The friendly plugin", flush=True)
        friendly = plugin_zip("friendly", {"hears": ["member_joined"], "blocks": ["latest"],
                                           "asks": [{"capability": "write_collection",
                                                     "target": "own"}]},
                              "friendly.wasm", True)
        out["friendly_zip_bytes"] = len(friendly)
        out["friendly_check_s"] = round(check_and_install(admin, "friendly", friendly), 2)
        print(f"   checked (compiled) in {out['friendly_check_s']} s", flush=True)
        make_guestbook(admin)
        print("4. The pages", flush=True)
        make_page(admin, "Plugin timing", PAGE, "Before the block.\n\n{{plugin friendly/latest}}"
                  "\n\nAfter the block.")
        make_page(admin, "Plugin timing baseline", BASELINE, "The same page, without the block.")
        view(args.port, PAGE, "Guestbook (latest)")  # It draws, before the clean restart.
    finally:
        out["memory_setup"] = watch.stop()

    print("5. Restarted (nothing compiled or kept); timing views", flush=True)
    restart(args.container)
    watch = MemoryWatch(args.container, os.path.join(args.results, "memory-plugin-calls.csv"))
    try:
        out.update(time_calls(args.port, args.warm_calls))
        if args.no_hostile:
            out["hostile"] = "skipped (--no-hostile)"
        else:
            print("6. The hostile plugin, hearing a member join", flush=True)
            admin = signed_in_admin(args.port, admin, secret, used_at)
            out["hostile"] = hostile_run(args.port, admin)
    finally:
        out["memory_calls"] = watch.stop()

    logs = subprocess.run([ENGINE, "logs", "--tail", "40", args.container],
                          capture_output=True, text=True)
    out["container_log_tail"] = [line for line in (logs.stdout + logs.stderr).splitlines()
                                 if "plugin" in line.lower()]
    with open(os.path.join(args.results, "plugin-timing.json"), "w", encoding="utf-8") as save:
        json.dump(out, save, indent=2)

    print("\nSummary")
    print(f"   check (compile) at upload:   {out['friendly_check_s']} s")
    print(f"   first call after a restart:  {out['first_call_ms']} ms (compile + call)")
    warm = out["warm_per_call_ms"]
    print(f"   warm call:                   median {warm['median']} ms, max {warm['max']} ms "
          f"(limit {CALL_SECONDS * 1000} ms)")
    print(f"   kept view (no call):         median {out['kept_view_ms']['median']} ms")
    for name in ("memory_setup", "memory_calls"):
        memory = out[name]
        print(f"   {name}: peak {memory.get('peak_mb')} MB, {memory.get('verdict')}")
    if isinstance(out["hostile"], dict):
        print(f"   hostile on_event stopped and logged {out['hostile']['hostile_stopped_logged_after_s']}"
              f" s after the join answered: {out['hostile']['hostile_log']}")
    print(f"Saved {os.path.join(args.results, 'plugin-timing.json')}")


if __name__ == "__main__":
    main()
