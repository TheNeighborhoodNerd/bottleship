# GeoMetrikks: where your visitors come from

[GeoMetrikks](https://github.com/GilbN/geometrikks) (by GilbN, MIT licence) reads your reverse
proxy's access log, works out which country each visit came from, and draws it on a map. Bottleship
connects to it like any other app: a **Visitor map** item on a board shows how many requests,
visitors and countries in the last day, week or month, and the countries with their counts.

Bottleship never installs or starts GeoMetrikks: you run it yourself, next to Bottleship, with its
own guide: [geometrikks.dev/docs](https://geometrikks.dev/docs). It needs its database
(TimescaleDB) and a free MaxMind GeoLite2 account for the country lookups.

## Connecting it

1. In GeoMetrikks, open **Settings → API keys** and make a key with the **Read** scope. Bottleship
   only reads, and it refuses a key that can also write (a write key can ban addresses).
2. In Bottleship, **Settings → App connections → Add**: choose GeoMetrikks, give its address (for
   example `http://geometrikks:8000`) and paste the key. **Check** should say "Read-only key".
3. On a board, add a **Visitor map** item and choose the connection, the window (day, week or month),
   how many countries, and the look: a list; a table with requests, errors and visitors per
   country; or a **map**, the world with each country shaded by its requests (brighter for more),
   and the same table under it so the numbers never depend on colour. Countries too small for the
   map (San Marino, Singapore) are in the table.

The item starts **admins only**. It shows countries and counts only, never anyone's address, city,
browser or the pages they opened, so opening it to members shows them nothing more personal.
It also says when GeoMetrikks has stopped reading logs or one of its machines has gone quiet.

## Things to set in GeoMetrikks

- **Its own page shows addresses.** Put it behind Bottleship's sign-in for admins only (Settings →
  Pages → Subdomains), or keep it on your home network.
- **How long it keeps addresses**: 180 days unless you change `ANALYTICS_RAW_RETENTION_DAYS`. A
  shorter time (it can't go under 4) keeps less about your visitors.
- **Which log it reads**: GeoMetrikks reads Caddy's, nginx's and Traefik's access logs from a folder
  you give it read-only. For Bottleship's own traffic, switch on **Access log for GeoMetrikks** on
  Settings → Proxy → More ([CADDY.md](CADDY.md#the-access-log-for-geometrikks)): your Caddy then
  writes a log without queries or headers that GeoMetrikks can read. Your own Caddy sites can join
  with `import bottleship_log`. See GeoMetrikks' guide for other proxies.

## What Bottleship keeps

Like every item, only the latest numbers and countries, replaced at each read (every five
minutes). See [PRIVACY.md](PRIVACY.md).

## Credits

The map's country shapes are Natural Earth's 1:110m countries (public domain,
[naturalearthdata.com](https://www.naturalearthdata.com)), simplified by `scripts/world-map.py`.
They show borders as Natural Earth draws them.
