# Running your site

Four small tools for the day-to-day: a banner, a "back soon" page, private
visitor counts, and a note when a new Bottleship is out. All of them are in the
admin pages, and only admins can change them.

## An announcement banner

**Admin, Announcements.** An announcement is a short message in a box at the
top of Bottleship's pages (and the sign-in screen and the dashboards) for a while.

- **Message:** plain words, up to 300 characters. No links or formatting.
- **Kind:** *Information* or *Warning*. The box always says which, in words.
- **Who sees it:** everyone, people who are signed in, or only the groups you
  tick. Someone outside the groups never sees it.
- **Starts / ends:** it starts now unless you choose a later time. An end time
  is needed, up to 90 days ahead. Times are in the time zone from Settings.
- You can **end it now** or **delete** it. After its end it stops showing, and
  Bottleship deletes it 30 days later. Up to 20 can be waiting or showing at once.

Banners are **not** shown on your subdomains: Bottleship never edits a
subdomain's pages.

## A "back soon" page

**Admin, Maintenance.** You can put one subdomain, one app behind Bottleship's
sign-in, or **the whole site** in maintenance. Visitors then see a short
"Back soon" page with your message (and when it should be back, if you say).
Browsers and search engines are told it is temporary (status 503, with
`Retry-After` when you give a time).

- **Admins and Co-Admins get in** where Bottleship can tell who they are: Bottleship's own
  pages (with a notice), private subdomains, and apps that need a sign-in.
  A subdomain or app that is open to everyone shows the page to everyone,
  admins too, because Bottleship can't tell who is visiting. Switch it off to look
  at it.
- **Never put in maintenance:** signing in, two-factor, your account page and
  the admin pages, so you can always get in and switch it off.
- **Putting the whole site in maintenance asks for your password again**
  (like other big changes). Switching anything off never does.
- Bottleship does not switch maintenance off by itself. The time you give is only
  shown to visitors.
- Each switch is in the activity log.

### When an app is down

If an app doesn't answer at all, visitors get Caddy's bare error. Bottleship's
Caddy file now shows its own "Back soon" page instead, for apps whose block
Bottleship writes. For an app whose block is in your own Caddyfile, add one more line
next to `import bottleship_gate`:

```
sonarr.example.com {
	import bottleship_gate
	import bottleship_down
	reverse_proxy localhost:8989
}
```

That page needs Caddy 2.6 or newer. **Send to Caddy again** after updating Bottleship.
The nginx settings Bottleship shows have the same page; Traefik can't do it, and
says so in its settings. (These were written from each program's manual and
checked by Bottleship's tests, not run against a real Caddy or nginx yet.)

nginx's login check (`auth_request`) can only pass on "no" answers of 401 or 403,
and it throws away the page that comes with them. So for an app behind nginx the
answer is 403, and the nginx settings Bottleship shows have a line
(`error_page 403 = @bottleship_gate_page`) that asks Bottleship again, as an
ordinary request, and shows you its "Back soon" page (still with status 403).
That line also means other refusals show Bottleship's page instead of nginx's
plain "403 Forbidden". This is written from nginx's manual and has not been
tested against a real nginx; if you still see nginx's own "403 Forbidden",
please tell us.

## Private visitor counts

**Admin, Visitors.** The last 30 days (views, signed-in visitors, other
visitors), and the top 20 pages over 7, 30 or 90 days.

What is counted: Bottleship's public and template pages, the dashboards, the pages of
your subdomains (not their pictures, scripts or styles), and each
person's first visit to an app each day.

Not counted: robots, admin pages, `HEAD` requests, and anything but a
successful page view.

**What is kept, and what isn't:** no cookies, and nothing about any person.

- People who aren't signed in are told apart by a one-way scramble (SHA-256)
  of their address, their browser's name and a **random number that is kept
  only in memory and thrown away every midnight** (in your time zone). It is
  never written to the disk, a backup or a log, so yesterday's scrambles can't
  be matched to today's, and nobody can turn one back into an address.
- People who are signed in are a scramble of the same number and their account
  number.
- Only daily totals are written down (day, page, three numbers), once a
  minute, and deleted after 13 months.
- If Bottleship restarts, it starts a new random number, so someone who comes back
  the same day may be counted twice.
- Memory is limited: 200,000 visitors and 10,000 different pages a day. Past
  that, views are still counted, new visitors are not, and the page says so.

**Where visitors come from (#460).** Below the totals, the Visitors page breaks visitors down
for the same 7, 30 or 90 days, for all places or one (Bottleship's own pages, a subdomain, an
app): **sources** (the site that sent them, by name only, or "Direct"), **campaign sources** and
**campaigns** (`utm_source` and `utm_campaign` in a link you shared, like
`?utm_source=newsletter`), **browsers**, **systems**, **devices** (phone, tablet, desktop),
**entry pages** (the first page they saw that day) and **countries**.

- Each visitor counts once a day for each place, by how they first arrived that day.
- Countries come from DB-IP's free list, which ships in the container image and is looked up
  inside Bottleship (nothing online). Visitors on your home network show as "Home network".
  Behind a Cloudflare tunnel, switch on real addresses on Settings → Proxy first
  ([CLOUDFLARE-TUNNEL.md](CLOUDFLARE-TUNNEL.md)), or every visitor is the tunnel.
- At most 500 values of each a day per place; more are counted as "Others".
- Only these totals are written down, and deleted after 13 months like the rest. The referring
  page and what was searched for, the browser's own name and the address are never kept.
- The country list is updated with Bottleship's releases (`scripts/update-countries.sh`).

## A note when a new Bottleship is out

Once a day (and once soon after start-up) Bottleship asks one web address for the
newest release: a plain request with `User-Agent: Bottleship/<version>`, and
nothing else. If a newer version exists, the admin home says so, with a link to
what is new. **Bottleship never updates itself.** To update, pull the new image and
start it again (see [INSTALL.md](INSTALL.md)).

- **Settings, Check for new versions** switches the check off (then nothing is
  sent at all) and changes the address. Only `https://` addresses are used, and
  never one that leads to this machine or your home network.
  Update checks never go to an address that isn't on the public internet, and
  networks using the local NAT64 prefix `64:ff9b:1::/48` can't check for updates
  through it.
- The standard address is Bottleship's own releases page. While that server only
  lets invited people in, the check finds nothing; use a public address if you
  have one.
- **Hide this until the next version** hides the notice on the admin home until
  a version newer than that one comes out.
- A check that fails is shown only on the Settings page, never as a warning.
