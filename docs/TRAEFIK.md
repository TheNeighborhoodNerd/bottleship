# Using the Traefik you already have

If you already run **Traefik 3**, you can keep it: Bottleship adds one settings file of its own, and your apps
get Bottleship's sign-in in front of them. If you have no reverse proxy yet, use [Caddy](CADDY.md) instead.
Bottleship looks after more of it.

Tried with Traefik 3.3 and 3.8.

## What Bottleship does, and what it leaves alone

- It writes **one file**, `bottleship.yml`, into the folder Traefik reads settings files from. It never changes
  your labels, your own files or Traefik's start settings.
- Before it writes, it asks Traefik what it runs. If one of your own routers already serves an address, or Traefik
  believes any visitor about their address, it says so and writes nothing.
- After it writes, it asks Traefik again. If Traefik hasn't taken the file within 15 seconds, the old file goes back.
- Each time you change an app, a site or the web address, the file is sent again by itself. If Traefik doesn't take
  it, every admin page says so until it does.
- Once a minute it looks whether each app is still behind the sign-in, and [alerts](ALERTS.md) you if one isn't.
- Traefik gets the certificates, as it does now.

## The quick way: one command

If your Traefik runs in a container, on the server, as your own account (not root):

```sh
podman exec bottleship bottleship setup-script > setup.sh    # rootful: sudo podman, Docker: docker
sh setup.sh
```

It finds your Traefik by itself when that has ports 80 and 443 and no Caddy service runs. It gives Bottleship's
container Traefik's settings folder and one of its networks, in a file of its own beside Bottleship's, and then
connects as the Proxy page does. It shows every change and asks before it makes any. If something goes wrong, or you
press Ctrl-C, it puts everything back. Your Traefik's own files and labels stay as they are. `sh setup.sh plan` only
shows what it would do.

- If Traefik already reads settings files from a folder of the server and has its API on, **it isn't restarted**.
- If one of those is missing, the command adds it, in a file of its own beside Traefik's: `compose.override.yaml` for
  Docker Compose, or a drop-in for Podman 5. Traefik takes that only when it starts, so **it restarts once**, and your
  sites are away for a few seconds. The command says so before it asks. It looks at what your sites answer before and
  after. If they aren't back as they were within a minute, that file goes and Traefik restarts as it was.
- An API it turns on gets a port that isn't published and a long random password. Traefik's file has only the hash.
- It adds nothing to a Traefik with a settings file (`traefik.yml`), without arguments, or with a
  `compose.override.yaml` already. It also leaves it when a restart would change more, because its file or image is
  newer than the container, or would lose certificates kept only in the container. Then it says why, shows the start
  settings to add, and changes nothing.
- If the API has an address of its own and a password, it asks for them.
- Bottleship can see everything in that folder that its user may read. Keep keys somewhere else.
- If Bottleship may not write in the folder, it shows the one line that lets it.
- It changes nothing and says why with Docker Swarm, with more than one Traefik, when Traefik isn't in a container,
  when Bottleship and Traefik run in different places (Docker, Podman, Podman as root), and when you already have a
  `compose.override.yaml` for Bottleship.

`sh setup.sh undo` first takes Bottleship's file out of Traefik, then gives Bottleship's container back as it was. If
the command gave Traefik start settings, those go too, with one more restart, and it says so before it asks. If apps would become open to anyone, it lists them and asks. What is left for you: **Go online** on **Settings → Proxy**.

## Set it up by hand

### 1. Share the settings folder

Traefik's file provider reads settings files from a folder. If you don't use it yet, add this to Traefik's start
settings:

```
--providers.file.directory=/etc/traefik/dynamic
--providers.file.watch=true
```

Give Bottleship's container the same folder, writable, and say where it is there:

```yaml
    volumes:
      - /your/traefik/dynamic:/etc/traefik/dynamic
    environment:
      BOTTLESHIP_TRAEFIK_DIR: /etc/traefik/dynamic
      BOTTLESHIP_CADDY_UPSTREAM: bottleship:8585
```

The last line is the name and port Traefik reaches Bottleship at. They also have to reach each other, so put them on
one container network.

### 2. Turn on Traefik's API

It is the part Traefik's dashboard uses. The better way has a password. Add `--api=true` to Traefik's start settings,
and put this in a file of your own in the folder, such as `api.yml`:

```yaml
http:
  routers:
    my-api:
      rule: "Host(`traefik.example.com`)"
      entryPoints: ["websecure"]
      service: "api@internal"
      middlewares: ["my-api-login"]
      tls: {}
  middlewares:
    my-api-login:
      basicAuth:
        users: ["admin:..."]
```

`htpasswd -nB admin` makes the line for `users`.

The short way is `--api.insecure=true`, which answers on port 8080 without a password. **Anyone who reaches that port
can read the key Traefik sends to Bottleship**, and with it could pretend to be at home. Use it only if nothing but
your own network reaches the port. Bottleship says so when the API has no password.

### 3. Connect

Restart Traefik and make Bottleship's container again. Then open **Settings → Proxy**, choose **Traefik**, give the
address of its API as Bottleship reaches it (such as `http://traefik:8080`) and press **Look at my Traefik**. You see
which addresses Bottleship will serve before anything is written. **Use Traefik** writes the file.

Then press **Go online**, as with Caddy.

## If you copied Traefik settings from Bottleship before

Take them out of your own file first. Bottleship finds them, names them and waits until they are gone.

## Behind something else, such as Cloudflare

Traefik only passes on a visitor's real address from places it trusts. List the address of what stands in front in
the entry point's `forwardedHeaders.trustedIPs`. Never use `forwardedHeaders.insecure`: any visitor could then say
they are at home.

## Middlewares on an entry point

What you put on a whole entry point (`entryPoints.websecure.http.middlewares`) runs **before** Bottleship's sign-in.
Bottleship looks at what is there:

- Limits, compression, redirects, security headers and the like are fine.
- One that lets people in by itself (`basicAuth`, `forwardAuth`, `ipAllowList`) stays, and Bottleship says so: whoever
  it turns away never sees Bottleship's sign-in. The same goes for a plugin, because nobody can tell what it does.
- One that changes the visitor's address (`X-Real-Ip`, `X-Forwarded-For`), the host, the cookies or the path is
  refused: Bottleship would believe it. Put it on your own routers instead.

If the entry point has a certificate resolver, Bottleship picks that one for its own addresses too.

## Stop using Traefik

**Settings → Proxy → Stop using Traefik** takes the file out again. It first lists which apps would become open to
anyone, because a router of yours takes over, and which addresses stop answering. If Bottleship is online, it goes
back to your home network first.

## When something is wrong

| The page says | What it means |
|---|---|
| Not safe yet, or Not safe | A router of yours serves the same address, or Traefik believes any visitor about their address, or a middleware on an entry point changes it. It names what to remove. |
| Put back | Traefik didn't take the new file, so the old one is running. What was wrong is listed; Traefik's own log says more. |
| An app may be open | Another router serves an app's address, or the sign-in was taken off. Remove what it names. |
| No answer | The API doesn't answer. What Traefik already runs keeps working. |
