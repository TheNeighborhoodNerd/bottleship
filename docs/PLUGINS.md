# Plugins

A **plugin** adds things to Bottleship: themes, page templates, kinds of collection (see
[COLLECTIONS.md](COLLECTIONS.md)) and a look of its own. Most plugins are **data only**: nothing
in them runs as a program, on the server or in anyone's browser (no scripts, no HTML, no SVG
pictures). Bottleship reads what they bring and draws it itself, with the same safety rules as
everything else.

A **code plugin** also holds a small program (`plugin.wasm`). It runs sealed off inside
Bottleship, in a WebAssembly sandbox: no internet, no files, nothing else on the server, and only
the permissions you approved when installing it. See [Code plugins](#code-plugins) below.

## Add, switch off, remove

Plugins are on **Settings → Plugins**. You need to be an admin signed in with two-factor.

1. Press **Confirm it's you** (once in a while Bottleship asks for your password again).
2. Choose the plugin's `.zip` file and press **Check the plugin**. Nothing is installed yet.
3. Bottleship shows **"This plugin wants to…"**: every theme, page template and picture it brings,
   and whether it adds its own CSS (and how big it is). This list comes from the plugin's files,
   not from what the plugin says about itself.
4. Press **Install**, or **Cancel**. (The checked file waits for an hour.)

A plugin with the same key as one already installed **replaces** it; the page says so before you
install. A theme package (a `.zip` with `theme.json` at the top) is added the same way: it becomes
a plugin with that one theme.

- **Switch off** keeps the plugin but stops everything it brings: its themes leave the Appearance page
  (a site using one goes back to Default), its templates leave the "New page" form, and its CSS
  stops. **Switch on** brings them back (pick the theme again on the Appearance page).
- **Remove** asks you to confirm it's you, then deletes the plugin and everything in it. Pages you
  made from its templates are yours and stay as they are, pictures included.

The activity log shows each plugin installed, switched on, switched off or removed.

## The library

**Settings → Plugins → See the library** lists the plugins Bottleship's makers wrote, such as
**Goals** (a progress bar for donations or any other goal). They come inside Bottleship (#426),
so Bottleship never contacts another server for them, and each release brings their fixes.
**Get** shows the same "This plugin wants to…" page as an uploaded zip; nothing is installed until
you say so there. To update a plugin after updating Bottleship, Get its newer version the same way.

- Uploading a zip of your own works as before, without the internet.
- A signed online library is still in the code but switched off: Bottleship has no library
  address unless `BOTTLESHIP_LIBRARY_URL` is set, and no page offers one. Deferred, image-only
  for now (2026-12-04); it may come back later.
- Plugins no longer come built into Bottleship. If Goals was installed before, it stays installed.

## If a plugin hides the buttons

- In your own browser: open `/plugins-off` on Bottleship's address (for example
  `http://bottleship.lan:8585/plugins-off`). That browser shows the plain Default look, with no
  plugin CSS and no custom CSS. Nobody else is affected. Switch the plugin off, then switch the
  look back on from the same page. (`/theme-off` does exactly the same.)
- On the server: `bottleship plugin off all`, or `bottleship plugin off <key>` for one. For
  example: `docker exec <container> bottleship plugin off all`.

## Making a plugin

A plugin is a `.zip` file holding only these (anything else is refused, so a mistake is noticed):

| File | |
|---|---|
| `plugin.json` | Required: what the plugin is (below) |
| `themes/<key>/theme.json` | A theme, with its own files beside it (see [THEMES.md](THEMES.md)) |
| `templates/<key>.json` | A page template |
| `collections/<key>.json` | A kind of collection: its fields and how it is shown ([COLLECTIONS.md](COLLECTIONS.md)) |
| `log-help/<key>.json` | Plain-language explanations for log lines (below) |
| `pictures/<name>.png`, `.jpg` or `.webp` | Pictures the templates show, up to 5 MB each |
| `style.css` | Its own CSS, up to 64 KB, added to every page |

The whole plugin may be up to 6 MB, with at most 64 files and 8 MB unpacked.

### `plugin.json`

```json
{
  "format": 1,
  "interface": 1,
  "key": "club",
  "name": "Club pages",
  "version": "1.0.0",
  "author": "Sam",
  "description": "Pages and a look for a club."
}
```

- `format` is always 1. `interface` is the plugin interface this plugin was made for; this
  Bottleship has interface **1**, and a plugin made for another one is refused with a message
  saying so.
- `key`: 1 to 32 characters, `a` to `z`, `0` to `9` and hyphens.
- `name` up to 40 characters, `author` up to 60, `description` up to 200 (both optional).
- `version`: letters, digits, dots and hyphens, like `1.0.0`.
- Unknown fields are refused.

### Page templates

```json
{
  "name": "Events",
  "description": "A list of what's on.",
  "body": "Coming up\n\n- Spring fair\n- Summer picnic\n\n![The hall](hall.png)"
}
```

The `body` is written the way Bottleship's page editor writes pages. A picture line
(`![what it shows](hall.png)`) needs that picture in the plugin's `pictures/` folder. **Making a
page from a template** (Pages → New page → the template under "From plugins") copies the text and
its pictures into the new page; from then on the page is yours.

### Log explanations

On a container's **Logs** page (Settings → Host settings), a line Bottleship recognises gets a short
explanation under it: what it means and what to try. Bottleship has its own list of common
problems. A plugin can add more, for the apps it knows, in `log-help/<key>.json`:

```json
{
  "explanations": [
    {
      "id": "jellyfin-transcode",
      "any": ["ffmpeg exited with code 1"],
      "title": "Jellyfin couldn't convert a video",
      "means": "The video converter stopped part way.",
      "try": "Check the transcode folder has free space, then play the video again."
    }
  ]
}
```

- `any`: the words to look for, 1 to 12 of them, each 3 to 80 characters. A line matches when it
  holds any of them, in any case. They are plain words, not patterns.
- `id`: `a` to `z`, `0` to `9` and hyphens. An explanation with the same `id` as one of
  Bottleship's own takes its place, so a plugin can say it better for its app. A plugin's other
  explanations are checked after Bottleship's own, so a broad word in a plugin never hides a more
  exact explanation.
- `title`, `means` and `try`: plain text, up to 600 characters each. They are shown as text, never
  as HTML.
- At most 200 explanations in a pack, 400 in all of one plugin's packs, and 256 KB per file.

Explanations are written by people and always say the same thing for the same line; nothing is
sent anywhere to explain a log.

### CSS

`style.css` is served as a stylesheet of its own (`/static/plugins/<key>.css`), linked after
Bottleship's own stylesheet and before the admin's own CSS, which has the last word. Because each
is a separate file, a mistake in one plugin's CSS (a comment never closed, say) can't spill into
another plugin's or the admin's. It can't load anything from other sites: the page's rules block
that.

## For people checking Bottleship's safety

- Plugins are installed only by admins with two-factor, after "Confirm it's you", from a page built
  from the plugin's files. Switching one on and removing one ask "Confirm it's you" too.
- **Switching a plugin off needs only an admin**, no two-factor and no password: on purpose, as it
  is part of the way out, and it only takes things away.
- An admin has at most one checked upload waiting; a new check replaces it, and waiting uploads
  are deleted after an hour.
- Every file is checked when the plugin is uploaded and again at Install: the zip reader of
  subdomain uploads and theme packages (names, damage, zip bombs, overlapping entries), the theme checks
  (colours, contrast, fixed choices), `plugin.json` and templates read with unknown fields refused,
  pictures checked by their first bytes (never SVG).
- Template text is drawn by Bottleship's own page code, which escapes everything.
- Code: `src/plugins/` (reading), `src/auth/plugins.rs` (storing), `src/web/pages/admin_plugins.rs`.

## What a plugin may do (capabilities)

Since step 29, the "This plugin wants to…" page also lists the plugin's **capabilities** in
plain words, and Bottleship allows nothing else. A plugin with collection shapes (like Goals)
may "show its own blocks on pages and dashboards" and "read the collections made from its own
kinds of collection". Themes, templates, pictures and CSS need none. The whole list is in
[CONNECTIONS.md](CONNECTIONS.md#what-plugins-may-do-capabilities).

## Code plugins

A code plugin can **react to events** (for example, someone joining) and **draw a block** on a
page, with `{{plugin <plugin>/<block>}}` on a line of its own.

**For owners:**

- Plugins from the official library are checked and signed, and install like any other.
- A plugin you upload yourself that holds a program isn't signed. It can only be installed while
  **Settings, Plugins, "Allow unsigned code plugins"** is on (off by default, with a warning).
  Turning it off stops every unsigned program at once.
- The plugin list says which plugins run a program, whether it is signed, and shows each one's
  recent log, including anything Bottleship refused it.
- Each call is stopped after **2 seconds**, **32 MB** of memory, or a fixed amount of work (about
  4,000 million WebAssembly steps; on a Raspberry Pi 4 a runaway plugin reaches it in about
  1.3 seconds, before the time limit). The plugin's log says which. An answer over 256 KB is refused,
  and a plugin runs at most 4 calls at once, so a broken plugin can't slow your pages down.

**For plugin writers:** write the program with the [Extism plugin kit](https://extism.org) (Rust,
Go, JavaScript and others) and compile it to WebAssembly. Add a `code` section to `plugin.json`:

```json
"code": {
  "hears": ["member_joined"],
  "blocks": ["latest"],
  "asks": [{ "capability": "write_collection", "target": "own" }]
}
```

- `hears`: event kinds (the same names as the API's, see [API.md](API.md)). Bottleship calls your
  `on_event` export with `{"kind", "subject", "at"}`.
- `blocks`: the blocks you draw. Bottleship calls `draw_block` with `{"block", "signed_in"}`; return
  **page text** (the same simple format as pages: headings, paragraphs, lists, links), never HTML.
  It is cleaned like page text, kept for 30 seconds, and drawn for everyone who may see the page.
- `asks`: what else you need while running. For now, `read_collection` and `write_collection`, on
  `"own"` (collections made from your plugin's own kinds of collection) or one collection by its
  address name. A plugin with kinds of collection may always read its own.
- Host functions (import them from `extism:host/user`), each taking and returning JSON text:
  `bottleship_read_rows` `{"collection"}` → `{"rows": [{"id", "values"}]}`;
  `bottleship_add_row` `{"collection", "values": {...}}` → `{"id"}`; `bottleship_log` (text, into
  your plugin's log). Anything not allowed answers `{"error": "refused: ..."}`, and is logged.
- There is no WASI, HTTP or file access: a program that imports them doesn't load.
- Examples: `tests/plugins/friendly` (a guestbook) and `tests/plugins/hostile` (everything that is
  stopped).

**For people checking Bottleship's safety:** the runtime is Extism `=1.41.0` on Wasmtime with
default features off (`src/codeplugins/`). Plugins are compiled once per version of their code and
each call gets a fresh instance. Every host function goes through `capabilities::allowed` with the
plugin as holder. There is no host function or capability for the agent, the host, containers,
other plugins' data, or the network. Tests: `tests/codeplugins.rs`.
