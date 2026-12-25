# Apps

**Settings → Apps** is where you set each of your apps up once: where Bottleship
reaches it, and its key. Dashboard widgets read through these, and later app integrations,
Boarding Pass and plugins you allow will too.

## Adding one

- **Name:** what you call it ("Sonarr", "Living room Pi-hole").
- **App:** Jellyfin, Pi-hole, Sonarr or Radarr (the apps Bottleship can read today), or
  "Another app".
- **Address:** where Bottleship reaches it **from the server**, like `http://192.168.1.5:8989`
  or `https://proxmox.lan:8006`. Usually a home-network address, not the one people open.
- **Key or password:** the app's API key (in its own settings), or Pi-hole's app password.
  Leave it empty if the app needs none.

Press **Check it** to ask the app once; Bottleship says whether it answered and whether the
key works.

Only admins with two-factor can add, change or remove connections, and the activity log
names each change (never the key).

## Found on your network

When a machine runs Ghostship and lets it list containers, the Found tab lists the apps
Bottleship recognised there, above the form. It recognises an app by its **exact image name**
(like `linuxserver/sonarr`; a look-alike such as `sonarr-exporter` is not matched) or, less
surely, by the port it publishes (those are marked "might be").

- **Add** opens the form filled in. An app that needs no key is added with one click; the rest
  only ask for the key and say where to find it. Nothing is sent to an app until you add it.
- **Scan now** looks again at what each machine last reported.
- **Hide** takes an app off the list; hidden ones can be shown again.
- **Add by hand** is always there too.

The suggested address starts with the name the machine calls itself (`nas.lan`). If Bottleship
can't reach the machine by that name, open the machine's page (**Settings → Host settings**) and
type a name or number in **Address for its apps**, like `192.168.1.20`; found apps then use it.
A name or number only (no `http://`, port or slash). Only admins with two-factor can set it,
and on the Admin's own machine only the Admin.

Bottleship never reads keys out of other apps' files.

## Keys stay put

- A key is sealed with Bottleship's key file and never shown again, not even to admins.
- **A key only goes to the address it was saved for.** Change the address and Bottleship asks
  for the key again, so nobody can point a saved key at a machine of their choosing.
- Bottleship never follows a redirect with a key, and never reads from its own back rooms
  (its own port, Caddy's admin port, link-local addresses).

## Apps with their own certificate

Proxmox, TrueNAS, UniFi and many other apps make their own https certificate, which no
browser or server trusts by default. For these, tick **This app uses its own certificate**:

1. Bottleship asks the app for its certificate and shows its **fingerprint** (a long string
   like `AB:CD:…`).
2. Compare it with the one your app shows (usually in its settings, under certificates).
3. Only if they match, tick **Yes, this is my app's certificate** and save again.

Bottleship then trusts **that one certificate** for that one connection. If the app ever shows
a different one (a new certificate, or something pretending to be your app), Bottleship
sends nothing and says so; check the new fingerprint and confirm it again.

Some apps renew their own certificate often (Caddy's local certificates last hours). Point
Bottleship at the app's own port instead, or expect to confirm again after each renewal.

## Widgets and connections

A widget tile reads through its app's connection. Typing an app's address on a widget uses
the connection for that app and address, and its saved key: leave the widget's key box
empty. Typing a key there changes the connection's key, for every widget using it.

Widget tiles from before connections were moved onto them the first time Bottleship started
with this version: one connection per app and address (two if two tiles had different keys).

Removing a connection lists the widgets that use it first; they stop showing news until
you give them another.

## What plugins may do (capabilities)

Every plugin, and later code plugins and outside programs with Bottleship's API, may only do
what you allowed when you installed it. The **"This plugin wants to…"** page lists it in plain
words, for example "Show its own blocks on pages and dashboards" or "Ask this app for
information: Sonarr". The list:

| Capability | In plain words |
|---|---|
| ask an app | Ask this app (a connection) for information |
| act on an app | Make changes in this app |
| read a collection | Read this collection's rows |
| write a collection | Add and change this collection's rows |
| draw blocks | Show its own blocks on pages and dashboards |
| hear events | Be told when something happens (a member joined, an app went down…) |
| manage app accounts | Create and remove accounts in this app |

**Nothing can ever reach the server's containers.** Container actions belong to the
Bottleship agent (a later step), come only from Bottleship's own screens, and no capability
for them exists.

## Events

Bottleship notes when a member joins or leaves, an app goes down or comes back, a scheduled
backup finishes or fails, and an edge warning appears. It hands each one, within a second, to
whatever was allowed to hear that kind, then forgets it. Nothing is kept. Today nothing
listens; Bottleship's API (webhooks) and code plugins will.
