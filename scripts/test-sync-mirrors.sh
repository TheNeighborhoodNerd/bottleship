#!/usr/bin/env bash
# Tests scripts/sync-mirrors.sh against throwaway git servers on this computer
# (nothing leaves it). Needs git, python3 and git's http-backend.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd -P)
sync="$here/sync-mirrors.sh"
work=$(mktemp -d)
server=
inside=
trap '[ -z "$server" ] || kill "$server" 2> /dev/null || true; rm -rf "$work"; [ -z "$inside" ] || rm -f "$inside"' EXIT
export HOME="$work/home" GIT_CONFIG_NOSYSTEM=1
mkdir -p "$HOME" "$work/srv" "$work/bin"
git config --global user.name Test
git config --global user.email test@example.invalid
git config --global init.defaultBranch main

# A git server that wants a user and a token for everything. /moved/ redirects.
cat > "$work/server.py" <<'PY'
import base64, http.server, os, subprocess, sys
root, portfile, seen = sys.argv[1:4]
tokens = {"forgejo": "SECRET-forgejo", "one": "SECRET-one", "two": "SECRET-two"}
backend = os.path.join(subprocess.check_output(["git", "--exec-path"], text=True).strip(), "git-http-backend")
class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.0"
    def log_message(self, *a): pass
    def do(self):
        path, _, query = self.path.partition("?")
        auth = self.headers.get("Authorization", "")
        if path.startswith("/moved/"):
            self.send_response(302)
            self.send_header("Location", self.path.replace("/moved/", "/one.git/", 1).replace("one.git/one.git", "one.git"))
            self.end_headers(); return
        name = path.strip("/").split("/")[0].removesuffix(".git")
        want = "Basic " + base64.b64encode(f"bot:{tokens.get(name)}".encode()).decode()
        if auth != want:
            if auth: open(seen, "a").write(f"wrong sign-in at {name}\n")
            self.send_response(401); self.send_header("WWW-Authenticate", 'Basic realm="git"'); self.end_headers(); return
        n = self.headers.get("Content-Length")
        if n is None and self.headers.get("Transfer-Encoding") == "chunked":
            body = b""
            while size := int(self.rfile.readline(), 16):
                body += self.rfile.read(size); self.rfile.readline()
        else:
            body = self.rfile.read(int(n or 0))
        env = dict(os.environ, GIT_PROJECT_ROOT=root, GIT_HTTP_EXPORT_ALL="1", REMOTE_USER="bot", PATH_INFO=path,
                   QUERY_STRING=query, REQUEST_METHOD=self.command, CONTENT_LENGTH=str(len(body)),
                   CONTENT_TYPE=self.headers.get("Content-Type", ""),
                   HTTP_CONTENT_ENCODING=self.headers.get("Content-Encoding", ""),
                   GIT_PROTOCOL=self.headers.get("Git-Protocol", ""))
        out = subprocess.run([backend], input=body, env=env, stdout=subprocess.PIPE).stdout
        head, _, rest = out.partition(b"\r\n\r\n")
        code, fields = 200, []
        for line in head.decode().split("\r\n"):
            k, _, v = line.partition(": ")
            if k == "Status": code = int(v.split()[0])
            else: fields.append((k, v))
        self.send_response(code)
        for k, v in fields: self.send_header(k, v)
        self.end_headers(); self.wfile.write(rest)
    do_GET = do_POST = do
s = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
open(portfile, "w").write(str(s.server_port))
s.serve_forever()
PY
for name in forgejo one two; do
    git init -q --bare "$work/srv/$name.git"
    git -C "$work/srv/$name.git" config http.receivepack true
done
python3 "$work/server.py" "$work/srv" "$work/port" "$work/wrong" &
server=$!
for _ in $(seq 50); do [ -s "$work/port" ] && break; sleep 0.1; done
base="http://127.0.0.1:$(cat "$work/port")"

# A git that writes down what it was started with.
real=$(command -v git)
cat > "$work/bin/git" <<WRAP
#!/bin/sh
{ printf '%s\n' "\$@"; env; } >> "$work/started"
exec "$real" "\$@"
WRAP
chmod +x "$work/bin/git"

conf="$work/mirrors.conf"
for name in forgejo one two; do echo "SECRET-$name" > "$work/$name.token"; chmod 600 "$work/$name.token"; done
write_conf() {
    cat > "$conf" <<CONF
# a comment
forgejo $base/forgejo.git bot $work/forgejo.token
one     ${1:-$base/one.git} bot $work/one.token

two     $base/two.git bot $work/two.token
CONF
    chmod 600 "$conf"
}
write_conf

run() { status=0; PATH="$work/bin:$PATH" "$sync" --config "$conf" "$@" > "$work/out" 2>&1 || status=$?; cat "$work/out" >> "$work/all-out"; }
fail() { echo "FAIL: $*"; cat "$work/out"; exit 1; }
# want <exit status> <what> [words the output must have]
want() {
    [ "$status" = "$1" ] || fail "$2: exit $status, not $1"
    [ -z "${3:-}" ] || grep -qF -- "$3" "$work/out" || fail "$2: the output doesn't say \"$3\""
    echo "ok: $2"
}
at() { "$real" -C "$work/srv/$1.git" rev-parse -q --verify "$2" || echo none; }

# Forgejo: main with two releases, a backup tag, a v-tag that isn't a release,
# and develop, which must never be sent.
src="$work/src"
git init -q "$src"
commit() { git -C "$src" commit -q --allow-empty -m "$1"; }
commit first; git -C "$src" tag -a v0.1.0-alpha.1 -m one
commit second; git -C "$src" tag -a v0.1.0 -m two
git -C "$src" tag backup/pre-rewrite; git -C "$src" tag vague
git -C "$src" branch develop
up() { git -C "$src" push -q "$work/srv/forgejo.git" "$@"; }
up main develop --tags

run --dry-run; want 0 "a dry run works"
[ "$(at one refs/heads/main)$(at two refs/heads/main)" = nonenone ] || fail "the dry run sent something"
grep -q "would send  v0.1.0 " "$work/out" || fail "the dry run doesn't say what it would send"

run; want 0 "a first run works"
for m in one two; do
    for ref in refs/heads/main refs/tags/v0.1.0 refs/tags/v0.1.0-alpha.1; do
        [ "$(at $m $ref)" = "$(at forgejo $ref)" ] || fail "$m has no $ref"
    done
    [ "$("$real" -C "$work/srv/$m.git" for-each-ref | wc -l)" = 3 ] || fail "$m was sent more than main and the releases"
done
run; want 0 "a second run changes nothing"
! grep -q "  sent " "$work/out" || fail "the second run sent something"

# What is checked out here doesn't matter: only what Forgejo has.
commit local-only
run; want 0 "a local commit isn't sent"
[ "$(at one refs/heads/main)" = "$(at forgejo refs/heads/main)" ] || fail "the local commit was sent"

# A branch or tag only the mirror has stays.
git -C "$work/srv/one.git" tag keep-me refs/heads/main
git -C "$work/srv/one.git" branch keep-me-too refs/heads/main

# A tag with other content is refused there; everything else still goes.
git -C "$work/srv/one.git" update-ref refs/tags/v0.2.0 refs/tags/v0.1.0
before=$(at one refs/tags/v0.2.0)
git -C "$src" tag -a v0.2.0 -m three; git -C "$src" tag -a v0.2.1 -m four; up main v0.2.0 v0.2.1
run --dry-run; want 1 "a dry run reports a changed tag"
run; want 1 "a changed tag is reported"
[ "$(at one refs/tags/v0.2.0)" = "$before" ] || fail "the tag was overwritten"
for ref in refs/heads/main refs/tags/v0.2.1; do
    [ "$(at one $ref)" = "$(at forgejo $ref)" ] || fail "$ref didn't go through beside the refusal"
done
[ "$(at two refs/tags/v0.2.0)" = "$(at forgejo refs/tags/v0.2.0)" ] || fail "the other mirror missed the tag"
[ "$(at one refs/tags/keep-me)" != none ] && [ "$(at one refs/heads/keep-me-too)" != none ] || fail "something was deleted"
git -C "$work/srv/one.git" tag -d v0.2.0 > /dev/null
run; want 0 "put right, it goes through"

# The server refusing one ref (a hook) doesn't stop the others.
printf '#!/bin/sh\n[ "$1" != refs/tags/v0.3.0 ]\n' > "$work/srv/two.git/hooks/update"
chmod +x "$work/srv/two.git/hooks/update"
commit third; git -C "$src" tag -a v0.3.0 -m five; git -C "$src" tag -a v0.3.1 -m six; up main v0.3.0 v0.3.1
run; want 1 "a ref the mirror refuses is reported"
[ "$(at two refs/tags/v0.3.1)" != none ] && [ "$(at one refs/tags/v0.3.0)" != none ] || fail "the others didn't go through"
rm "$work/srv/two.git/hooks/update"; run; want 0 "and goes through later"

# A mirror's main with its own commit is refused.
own=$(git -C "$work/srv/one.git" commit-tree -m own -p refs/heads/main 'refs/heads/main^{tree}')
git -C "$work/srv/one.git" update-ref refs/heads/main "$own"
run; want 1 "a main that went its own way is reported"
[ "$(at one refs/heads/main)" = "$own" ] || fail "main was overwritten"
git -C "$work/srv/one.git" update-ref refs/heads/main "$(at forgejo refs/heads/main)"

# A release tag that isn't on main is refused.
git -C "$src" checkout -q -b side; commit side; git -C "$src" tag -a v9.0.0 -m nine; git -C "$src" checkout -q main
up v9.0.0
run; want 1 "a release that isn't on main is reported"
[ "$(at one refs/tags/v9.0.0)" = none ] || fail "it was sent"
git -C "$work/srv/forgejo.git" tag -d v9.0.0 > /dev/null

# A mirror that can't be reached doesn't stop the other.
commit fourth; up main
write_conf "http://127.0.0.1:1/one.git"
run; want 1 "a mirror that is down is reported"
[ "$(at two refs/heads/main)" = "$(at forgejo refs/heads/main)" ] || fail "the other mirror missed main"

# A redirect is refused, so the token isn't taken elsewhere.
write_conf "$base/moved/one.git"
run; want 1 "a redirect is refused"
[ ! -e "$work/wrong" ] || fail "a token went to the wrong place: $(cat "$work/wrong")"

# What isn't set up right stops before anything is sent.
write_conf "https://bot:SECRET@example.invalid/x.git"; run; want 2 "a token in an address is refused" "must not hold"
write_conf "http://example.invalid/x.git"; run; want 2 "plain http is refused" "must start with https"
write_conf; chmod 644 "$work/one.token"; run; want 2 "a token others can read is refused" "others can read $work/one.token"; chmod 600 "$work/one.token"
chmod 644 "$conf"; run; want 2 "a config others can read is refused" "others can read $conf"; chmod 600 "$conf"
inside=$(mktemp "$here/.test-token.XXXXXX"); echo x > "$inside"
sed -i "s#$work/one.token#$inside#" "$conf"; run; rm -f "$inside"; want 2 "a token inside the repository is refused" "inside the repository"
write_conf; run --nope; want 2 "an unknown option is refused" "unknown option"

# Even with tracing on, no token was in an argument, the environment or the output.
commit fifth; up main
GIT_TRACE=1 GIT_TRACE_CURL=1 GIT_CURL_VERBOSE=1 run; want 0 "a run with tracing on works"
! grep -aqE "SECRET-(forgejo|one|two)|$(printf 'bot:SECRET-one' | base64)" "$work/started" "$work/all-out" \
    || fail "a token showed"
echo "ok: no token in any argument, environment or output"
echo "All passed."
