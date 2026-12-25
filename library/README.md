# The plugin library (source)

The plugins of Bottleship's library, in source form: one folder per plugin, in the same format as
any plugin (see [docs/PLUGINS.md](../docs/PLUGINS.md)). **Since #426 (2026-12-04) every folder
here is built into Bottleship** (`src/library/built_in.rs`; a unit test checks each folder and
file is listed there), so the library comes with each release and nothing is published online.
People get these plugins from **Settings → Plugins → See the library**, and nothing runs until an
admin approves what the plugin asks for. A new plugin needs its folder here and its lines in
`built_in.rs`.

The rest of this file is about the signed **online** library, which is switched off for now and
kept so it can come back.

- `goals/`: a progress bar for donations or any other goal (f100).
- `evershop/`: orders and sales from an EverShop online shop on a dashboard tile (admins only at
  first). Its key is the shop admin's `email:password`; it is read every 5 minutes, since EverShop
  allows 8 sign-ins per 15 minutes.

## Publishing

`scripts/library.sh <signing key> <out folder>` zips each folder, writes `index.json` (each
plugin's version, file, size and SHA-256) and signs it (`index.json.sig`, Ed25519) with the
library's private key. Copy the out folder to wherever the library is served
(`BOTTLESHIP_LIBRARY_URL`). Bottleship refuses a list whose signature doesn't check out with the
public key built into it (`src/library/mod.rs`), a zip whose hash isn't the listed one, and a
list whose `serial` is lower than one it has seen (the script uses the time, so it only goes up).

**Where it lives:** nowhere for now. Bottleship has no library address unless
`BOTTLESHIP_LIBRARY_URL` is set (deferred, image-only for now, 2026-12-04, #427). If the online
library comes back, its list and zips are copied to that address, so `<address>/index.json` is
the list.

**Publishing, step by step** (#426), on the key holder's own computer:

1. In an up-to-date copy of this repository: `scripts/library.sh ~/library-signing.pem library-out`
   (the path is wherever the key is kept; it needs `python3` and OpenSSL 3).
2. Copy **every** file in `library-out` into the website's `library/` folder, replacing the old
   ones: the zips, `index.json`, `index.json.sig` and `index.html` (the page people see at
   `https://bottleship.tech/library/`, listing each plugin; Bottleship never reads it).
3. Check: `https://bottleship.tech/library/index.json` opens, and on any Bottleship
   **Settings → Plugins → Check the library** lists the plugins. A "signature doesn't check out"
   there means the list was signed with a key Bottleship doesn't have, or a file was changed after
   signing.

Whoever serves the files needn't be trusted, and a cache (such as Cloudflare's) can't do harm: an
older list is refused, and a changed file doesn't match the signed hash. The page may be served with
the site's usual look; the four kinds of file must reach Bottleship unchanged.

**The keys (#427, 2026-12-03):** Bottleship trusts a list signed with any one of the keys in
`PUBLIC_KEYS` (`src/library/mod.rs`). One maintainer holds the main key and another a backup, so losing one
doesn't need an emergency release. Each private half is made on its holder's own computer and
kept in a password manager plus one offline copy (for example an encrypted USB stick). It never
goes into this repository, to dev-box or to an AI agent. Only the public half is shared.
Whoever holds a key decides what every Bottleship trusts.

The key made on dev-box on 2026-11-20 is in the list until the maintainers' public halves replace
it, then it is deleted.

**Making a key** (OpenSSL 3; on a Mac, Homebrew's `openssl@3`, as the Mac's own `openssl` may not
make Ed25519 keys):

```sh
openssl genpkey -algorithm ed25519 -out library-signing.pem
chmod 600 library-signing.pem
# The public half, in the form Bottleship wants. Post this line on #427:
openssl pkey -in library-signing.pem -pubout -outform DER | tail -c 32 \
  | base64 | tr '+/' '-_' | tr -d '=\n'; echo
```

Sign with `scripts/library.sh library-signing.pem <out folder>`. If a key is lost or leaked,
take its line out of `PUBLIC_KEYS`, add a new one, and release Bottleship.

- **bazarr**, **adguardhome** (step 45g) and **transmission** (#59, its reads post with the
  `post_to_app` permission): integration plugins that used to be built in. Same files
  and tests as before (`tests/integrations.rs` reads them from here, under uploaded files' rules).
