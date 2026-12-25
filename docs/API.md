# Bottleship's API

For programs: a phone app, a script on a tablet, another tool. A program uses a **token** that
holds only the powers you give it, the same ones a plugin can ask for. It can never do more: it
can't sign in, open an admin page, or make tokens.

## A token for a program

**Settings → Access tokens → Make a token for a program** (admins with two-factor): a name, what it may
do, and (if it hears events) the address it listens on. The token (`bst_…`) and the events secret
are shown once.

| Power | What it allows |
|---|---|
| Read a collection | `GET` its rows |
| Add and change rows in a collection | `POST`, `PUT`, `DELETE` its rows |
| Ask an app for information | read an app connection through its integration (its key stays in Bottleship) |
| Be told when something happens | events of that kind are sent to the program |

A token works only in the `Authorization: Bearer` header, stops when it is revoked, runs out, or
its maker is no longer an admin. Changes it makes are in the activity log under the admin who made
it. Ten wrong tokens from one address stop that address for 15 minutes.

## Asking

Answers are JSON. `401`: no token, or one that doesn't work. `403`: the token may not do that (the
same answer when the thing doesn't exist). `422`: the change was refused, with the reason.

```sh
T="Authorization: Bearer $BOTTLESHIP_TOKEN"
B=https://bottleship.example.com

curl -H "$T" $B/api/v1/me                                   # its name and powers
curl -H "$T" $B/api/v1/collections/donations/rows           # rows
curl -H "$T" -X POST $B/api/v1/collections/donations/rows \
     -d '{"values": {"name": "May", "goal": "100", "raised": "40"}}'      # → {"id": 7}
curl -H "$T" -X PUT $B/api/v1/collections/donations/rows/7 \
     -d '{"values": {"name": "May", "goal": "100", "raised": "60"}}'
curl -H "$T" -X DELETE $B/api/v1/collections/donations/rows/7
curl -H "$T" $B/api/v1/connections/3/read                   # {"lines": [{"main", "sub", "at"}]}
```

Values are typed the way the collection's form takes them (`"40"`, `"2026-11-20"`). `PUT` replaces
the whole row: send every field. A field the collection doesn't have is refused (`422`), so a typo
never empties one. Refusals say what was wrong, like `value_invalid:goal` or `too_many_rows`.

## Events

Each event the token may hear is `POST`ed to its address:

```json
{"id": "9f2c…", "event": "app_down", "subject": "Sonarr", "at": 1794985200}
```

with `X-Bottleship-Event: app_down` and `X-Bottleship-Signature: sha256=<hex>`, the HMAC-SHA256 of
the body with the events secret. Check it before trusting the event:

```python
import hmac, hashlib
expected = "sha256=" + hmac.new(secret.encode(), body, hashlib.sha256).hexdigest()
ok = hmac.compare_digest(expected, request.headers["X-Bottleship-Signature"])
```

Then ignore an `id` you have already seen, and one whose `at` is more than a few minutes old (so a
copied event can't be sent to you again later). Events to one program arrive one at a time, in
order. The address must be `https://`, or `http://` on your home network (a local name or private
address), so usernames never cross the internet unencrypted.

Kinds: `member_joined`, `member_left`, `app_down`, `app_up`, `app_still_down`, `backup_finished`,
`backup_failed`, `edge_warning`. `app_still_down` is an app that stays down, sent again every few
missed checks if its check is set to (Settings, Status checks); it can't be ticked on its own: a
program granted `app_down` hears it. Three tries (waiting 5 and 30 seconds), then dropped; Settings → Access tokens shows how
the last one went. Answer with any `2xx`.
