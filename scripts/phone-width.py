#!/usr/bin/env python3
"""Checks that no settings page scrolls sideways on a phone (390px), with an
unread Inbox message (#232). Starts its own throwaway Bottleship on port 8599.

Usage: scripts/phone-width.py <bottleship binary>

Needs Chromium, chromedriver and Python's selenium. Run by hand after changing
the settings menu or page layout; CI has no browser. Exits 1 if a page is wide."""
import http.client, json, os, shutil, socket, sqlite3, subprocess, sys, tempfile, time, urllib.parse
from selenium import webdriver
if len(sys.argv) != 2:
    sys.exit(__doc__)
BIN = sys.argv[1]
PORT, PASSWORD = 8599, "correct horse battery"
HOST = f"bottleship.lan:{PORT}"
DATA = tempfile.mkdtemp()

def post(path, body):
    c = http.client.HTTPConnection("127.0.0.1", PORT)
    c.request("POST", path, urllib.parse.urlencode(body), {"Host": HOST,
        "Content-Type": "application/x-www-form-urlencoded",
        "Sec-Fetch-Site": "same-origin", "Origin": f"http://{HOST}"})
    r = c.getresponse(); r.read()
    return r.status, next((v.split(";")[0] for k, v in r.getheaders()
        if k.lower() == "set-cookie" and "bottleship_session" in v), None)

srv = subprocess.Popen([BIN], env=dict(os.environ, BOTTLESHIP_DATA_DIR=DATA, BOTTLESHIP_PORT=str(PORT),
                                BOTTLESHIP_SETUP_CODE="PHONE-WIDTH-SETUP-CODE"),
                       stdout=subprocess.DEVNULL, stderr=subprocess.STDOUT)
d = None
try:
    for _ in range(120):
        try: socket.create_connection(("127.0.0.1", PORT), 1).close(); break
        except OSError: time.sleep(0.5)
    st, ck = post("/setup", {"setup_code": "PHONE-WIDTH-SETUP-CODE", "username": "Sam", "password": PASSWORD, "password_again": PASSWORD})
    assert ck, st
    dbs = [os.path.join(DATA, f) for f in os.listdir(DATA) if f.endswith((".db", ".sqlite", ".sqlite3"))]
    db = sqlite3.connect(dbs[0])
    db.execute("INSERT INTO contact_messages (page_title, body, received_at) VALUES ('Contact','hello',?)", (int(time.time()),))
    db.commit(); db.close()
    o = webdriver.ChromeOptions(); o.binary_location = "/usr/bin/chromium"
    for a in ["--headless=new", "--no-sandbox", "--host-resolver-rules=MAP bottleship.lan 127.0.0.1"]: o.add_argument(a)
    d = webdriver.Chrome(options=o, service=webdriver.ChromeService(executable_path="/usr/bin/chromedriver"))
    d.execute_cdp_cmd("Emulation.setDeviceMetricsOverride", {"width": 390, "height": 844, "deviceScaleFactor": 1, "mobile": True})
    d.get(f"http://{HOST}/login"); n, v = ck.split("=", 1); d.add_cookie({"name": n, "value": v, "path": "/"})
    d.get(f"http://{HOST}/admin")
    pages = d.execute_script("return [...new Set([...document.querySelectorAll('.settings-menu a, .admin-group a')].map(a=>a.getAttribute('href').split('#')[0]).filter(h=>h&&h.startsWith('/admin')))]")
    bad = 0; seen = 0
    for p in ["/admin"] + [p for p in pages if p != "/admin"]:
        d.get(f"http://{HOST}{p}")
        time.sleep(0.2)
        r = d.execute_script("""const e=document.documentElement;return {sw:e.scrollWidth,cw:e.clientWidth,
          badge:document.querySelectorAll('.settings-menu .count').length,
          out:[...document.querySelectorAll('body *')].filter(x=>getComputedStyle(x).position=='absolute'&&x.getBoundingClientRect().right>e.clientWidth+1).map(x=>x.className+':'+Math.round(x.getBoundingClientRect().right)).slice(0,4)}""")
        seen += r["badge"] > 0
        if r["sw"] > r["cw"]: bad += 1; print("WIDE", p, json.dumps(r))
    print(f"{len(pages)} pages, {seen} with the unread badge in the menu, {bad} wider than the screen")
    assert pages and seen == len(pages), "the menu or its unread badge is missing, so this checked nothing"
    if bad:
        sys.exit(1)
finally:
    if d: d.quit()
    srv.terminate(); srv.wait(); shutil.rmtree(DATA, ignore_errors=True)
