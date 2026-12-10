#!/usr/bin/env python3
"""Bottleship load test for small boards: what an owner does on a busy day, with no browser.

    python3 -I scripts/pi/load-test.py <port> <container> [--site-mb 2048] [--results DIR]

Against a Bottleship with EMPTY data (run-checks.sh starts one), on this machine's <port>:

1. makes the admin and turns on two-factor (the codes are worked out here, like a phone app),
2. uploads a big zipped website (incompressible files, so nothing shrinks it),
3. sets the backup passphrase and turns on daily backups with the website files: the first
   backup is made within a minute, so this waits for it,
4. times one password check, then signs in from 4 browsers at once, three times (each is a slow,
   memory-hungry password hash; more than 4 at once from one address is refused by design).

Prints and saves (load-test.json) how long each part took. Memory is memory-watch.sh's job.
Uses only Python's standard library, plus curl for the big upload (it streams the file).
"""
import argparse
import base64
import hashlib
import hmac
import http.client
import json
import os
import re
import shutil
import struct
import subprocess
import sys
import threading
import time
import urllib.parse
import zipfile

# Podman unless BOTTLESHIP_ENGINE says docker; scripts/pi/engine.sh picks the same way.
ENGINE = os.environ.get("BOTTLESHIP_ENGINE") or ("podman" if shutil.which("podman") else "docker")

HOST = "bottleship.lan:8585"  # As scripts/smoke-test.sh: a name Bottleship treats as its own.
USERNAME = "Sam"
SETUP_CODE = os.environ.get("BOTTLESHIP_SETUP_CODE", "PI-CHECKS-SETUP-CODE-0000")
PASSWORD = "load test password, long enough"
PASSPHRASE = "load test backup passphrase"
SITE = "big.bottleship.lan"
# Bottleship counts every sign-in as a wrong try *before* checking it, and takes it back when it
# turns out right (src/auth/limits.rs, charge/refund), so parallel guessing can't slip past the
# limit of 5 wrong tries per address. All the test's sign-ins come from one address, so more
# than 4 at once would be refused by design. 4 at once still fills all 3 hashing places.
SIGN_INS_AT_ONCE = 4
SIGN_IN_ROUNDS = 3


class Browser:
    """One visitor: a cookie, and requests that look like they came from Bottleship's own pages."""

    def __init__(self, port):
        self.port = port
        self.cookie = None

    def send(self, method, path, form=None, timeout=600):
        body = urllib.parse.urlencode(form).encode() if form is not None else None
        headers = {"Host": HOST, "Sec-Fetch-Site": "same-origin"}
        if body is not None:
            headers["Content-Type"] = "application/x-www-form-urlencoded"
        if self.cookie:
            headers["Cookie"] = self.cookie
        connection = http.client.HTTPConnection("127.0.0.1", self.port, timeout=timeout)
        try:
            connection.request(method, path, body=body, headers=headers)
            answer = connection.getresponse()
            text = answer.read().decode("utf-8", "replace")
            for name, value in answer.getheaders():
                if name.lower() == "set-cookie":
                    pair = value.split(";", 1)[0]
                    self.cookie = None if pair.endswith("=") else pair
            return answer.status, answer.getheader("Location", ""), text
        finally:
            connection.close()

    def post(self, path, form):
        return self.send("POST", path, form)

    def get(self, path):
        return self.send("GET", path)


def expect(what, got, *wanted):
    if got not in wanted:
        sys.exit(f"FAIL: {what}: answered {got}, expected {' or '.join(map(str, wanted))}")


def totp(secret, at=None, digits=6, period=30):
    """RFC 6238, as a phone app does it (SHA-1, 6 digits, 30 seconds)."""
    key = base64.b32decode(secret.upper() + "=" * (-len(secret) % 8))
    counter = int((time.time() if at is None else at) // period)
    mac = hmac.new(key, struct.pack(">Q", counter), hashlib.sha1).digest()
    offset = mac[-1] & 0x0F
    number = struct.unpack(">I", mac[offset:offset + 4])[0] & 0x7FFFFFFF
    return str(number % 10 ** digits).zfill(digits)


def hidden(html, name):
    found = re.search(r'name="%s"[^>]*value="([^"]*)"|value="([^"]*)"[^>]*name="%s"' % (name, name), html)
    if not found:
        sys.exit(f"FAIL: no hidden field {name!r} on the page")
    return found.group(1) or found.group(2)


def timed(times, name, work):
    started = time.monotonic()
    result = work()
    times[name] = round(time.monotonic() - started, 1)
    print(f"   {name}: {times[name]} s", flush=True)
    return result


def make_admin_with_two_factor(port):
    admin = Browser(port)
    status, _, _ = admin.post("/setup", {"setup_code": SETUP_CODE, "username": USERNAME, "password": PASSWORD,
                                         "password_again": PASSWORD})
    expect("making the admin", status, 303)
    # Starting two-factor asks for the password again (the account page's proof field).
    status, _, page = admin.post("/account/two-factor/start", {"two_factor_proof": PASSWORD})
    expect("starting two-factor", status, 200)
    found = re.search(r'<code class="key">([^<]+)</code>', page)
    if not found:
        sys.exit("FAIL: the two-factor page shows no key")
    secret = found.group(1).replace(" ", "")
    used_at = time.time()
    status, _, page = admin.post("/account/two-factor/confirm", {"code": totp(secret, at=used_at)})
    expect("confirming two-factor", status, 200)
    if "recovery codes" not in page:
        sys.exit("FAIL: two-factor was not turned on (no recovery codes shown)")
    return secret, used_at


def wait_for_a_new_code(used_at):
    """Bottleship accepts each code once. Trying the one just used would be refused, and the
    refusal counts as a wrong try from this address, which the sign-ins at once later trip over.
    So wait for the next 30-second code instead."""
    while int(time.time() // 30) == int(used_at // 30):
        time.sleep(1)


def sign_in(port, secret):
    """Password, then the code: a full session, as needed for the Backups page."""
    browser = Browser(port)
    status, _, page = browser.post("/login", {"username": USERNAME, "password": PASSWORD})
    expect("signing in (password)", status, 200)
    status, _, _ = browser.post("/login/code", {"pending": hidden(page, "pending"),
                                                "code": totp(secret)})
    expect("signing in (code)", status, 303)
    return browser


def big_zip(folder, megabytes):
    """A zipped website of incompressible files, made once and kept for later runs."""
    path = os.path.join(folder, f"big-site-{megabytes}mb.zip")
    if os.path.exists(path):
        return path
    print(f"   making a {megabytes} MB test site (once): {path}", flush=True)
    piece = 32  # MB per file
    partial = path + ".partial"
    with zipfile.ZipFile(partial, "w", zipfile.ZIP_STORED, allowZip64=True) as site:
        site.writestr("index.html", "<!doctype html><title>Big</title><p>A big test site.</p>")
        for number in range((megabytes + piece - 1) // piece):
            with site.open(f"files/part-{number:03}.bin", "w", force_zip64=True) as out:
                for _ in range(piece):
                    out.write(os.urandom(1024 * 1024))
    os.replace(partial, path)
    return path


def upload_site(admin, zip_path):
    """The admin's 'Add a site' form; curl streams the zip rather than holding it in memory.

    The session cookie goes to curl on stdin (-K -), not on its command line, where any local
    user could read it with ps.
    """
    done = subprocess.run(
        ["curl", "-sS", "-K", "-", "-o", "/dev/null", "-w", "%{http_code}", "--max-time", "3600",
         "-H", f"Host: {HOST}", "-H", "Sec-Fetch-Site: same-origin",
         "--form-string", f"address={SITE}", "-F", f"site_file=@{zip_path};type=application/zip",
         f"http://127.0.0.1:{admin.port}/admin/pages/subdomains/website/add"],
        input=f'header = "Cookie: {admin.cookie}"\n', capture_output=True, text=True)
    if done.stdout.strip() != "303":
        sys.exit(f"FAIL: uploading the big site: answered {done.stdout.strip()}, expected 303 "
                 f"{done.stderr.strip()}")


def backups_in(container):
    """The finished backups in the container's data folder, read with the small curl image's ls.

    A backup is written under a temporary name and renamed when complete (backup/make.rs), so
    a name ending in .bottleship-backup is a finished one. Runs as Bottleship's own user (65532)
    so the folder's permissions apply as they do to Bottleship.
    """
    done = subprocess.run(
        [ENGINE, "run", "--rm", "--pids-limit=2048", "--user", "65532", "--volumes-from", container,
         "--entrypoint", "ls", "docker.io/curlimages/curl:8.11.1", "/data/backups"],
        capture_output=True, text=True)
    # The folder appears with the first backup, so "missing" just means "not yet".
    if done.returncode != 0 and "No such file" not in done.stderr:
        sys.exit(f"FAIL: could not look in the backups folder: {done.stderr.strip()}")
    return [name for name in done.stdout.split() if name.endswith(".bottleship-backup")]


def back_up(admin, container):
    # The Backups forms need a sign-in from the last 10 minutes (src/web/confirm.rs). A big upload
    # on a slow board can take longer, so each form also carries the password, as the
    # "confirm it's you" page would.
    again = {"confirm_it_is_you": PASSWORD}
    status, _, _ = admin.post("/admin/backups/passphrase",
                              {"passphrase": PASSPHRASE, "passphrase_again": PASSPHRASE, **again})
    expect("setting the backup passphrase", status, 303)
    status, _, _ = admin.post("/admin/backups/schedule",
                              {"schedule": "daily", "time": "03:00", "website_files": "yes", **again})
    expect("turning on daily backups", status, 303)
    deadline = time.monotonic() + 3600
    while time.monotonic() < deadline:
        made = backups_in(container)
        if made:
            return made[0]
        # A failed scheduled backup makes no file, only a notice on this page: stop at once.
        status, _, page = admin.get("/admin/backups")
        if "The last scheduled backup failed" in page:
            reason = re.sub(r"<[^>]+>", " ", page.split("The last scheduled backup failed", 1)[1])
            sys.exit(f"FAIL: the backup failed: {' '.join(reason.split())[:300]}")
        time.sleep(10)
    sys.exit("FAIL: no backup was made within an hour of turning the schedule on")


def sign_in_burst(port):
    """Many people signing in at once: each password check is a 19 MiB hash, three at a time."""
    answers = []

    def one():
        # A sign-in that crashes (timeout, connection refused) counts as a failed one, rather than
        # quietly not counting at all.
        try:
            status, _, page = Browser(port).post("/login", {"username": USERNAME, "password": PASSWORD})
            answers.append(status == 200 and "Enter your code" in page)
        except OSError as error:
            print(f"   a sign-in failed: {error}", flush=True)
            answers.append(False)

    threads = [threading.Thread(target=one) for _ in range(SIGN_INS_AT_ONCE)]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()
    good = answers.count(True)
    if good != SIGN_INS_AT_ONCE:
        sys.exit(f"FAIL: only {good} of {SIGN_INS_AT_ONCE} sign-ins at once worked")


def password_check(port):
    """One password step on its own: about one Argon2 hash, the slowest part of signing in."""
    status, _, page = Browser(port).post("/login", {"username": USERNAME, "password": PASSWORD})
    if status != 200 or "Enter your code" not in page:
        sys.exit(f"FAIL: a single sign-in answered {status}")


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("port", type=int)
    parser.add_argument("container")
    parser.add_argument("--site-mb", type=int, default=2048)
    parser.add_argument("--results", default=os.path.expanduser("~/bottleship-pi-results"))
    args = parser.parse_args()
    os.makedirs(args.results, exist_ok=True)
    zip_path = big_zip(os.path.expanduser("~/bottleship-pi-results"), args.site_mb)

    times = {}
    print("1. The admin, with two-factor", flush=True)
    secret, used_at = timed(times, "admin_and_two_factor_s",
                            lambda: make_admin_with_two_factor(args.port))
    wait_for_a_new_code(used_at)  # Not timed: up to 30 s of waiting, not of Bottleship.
    admin = timed(times, "sign_in_s", lambda: sign_in(args.port, secret))
    print(f"2. A {args.site_mb} MB website", flush=True)
    timed(times, "upload_site_s", lambda: upload_site(admin, zip_path))
    print("3. A backup with the website files", flush=True)
    timed(times, "backup_s", lambda: back_up(admin, args.container))
    print("4. Sign-ins", flush=True)
    timed(times, "one_password_check_s", lambda: password_check(args.port))
    for round_number in range(1, SIGN_IN_ROUNDS + 1):
        timed(times, f"sign_ins_{SIGN_INS_AT_ONCE}_at_once_round_{round_number}_s",
              lambda: sign_in_burst(args.port))

    times["site_mb"] = args.site_mb
    with open(os.path.join(args.results, "load-test.json"), "w", encoding="utf-8") as out:
        json.dump(times, out, indent=2)
    print("Load test done.")


if __name__ == "__main__":
    main()
