# Putting Bottleship online through a Cloudflare Tunnel

A **Cloudflare Tunnel** lets your home server be reached from the internet without opening ports
on your router: a small program, `cloudflared`, runs at home and keeps a connection open to
Cloudflare, and Cloudflare sends your visitors down it. It's useful behind a provider that won't
give you a public address (CGNAT), or when you can't change the router.

## Know this first: Cloudflare sees everything

With a tunnel, **Cloudflare decrypts every visit**: your pages, your apps, sign-in forms with
passwords, media you stream. That's how the tunnel works; it isn't a setting you can turn off. If
that's not acceptable, use one of the alternatives below. Cloudflare's terms also limit streaming
video through their network on the free plan, so Jellyfin or Plex through a tunnel may break their
rules.

## How it fits with Bottleship

Bottleship only trusts visits that come **through your Caddy** (it checks Caddy's secret key on
every request). So the tunnel must point at **Caddy**, never at Bottleship's own port:

```
visitor → Cloudflare → cloudflared (at home) → Caddy → Bottleship and your apps
```

Pointing the tunnel straight at Bottleship's port doesn't work: Bottleship refuses those visits and
lists them on Settings → Proxy as "without going through your Caddy".

## One page, step by step (Settings → Cloudflare → Go online with Cloudflare)

The page has six steps: your web address, the tunnel, the token, starting `cloudflared`, telling
visitors apart, and going online. It needs Caddy connected on the Proxy page first. A step is only
ticked when Bottleship has seen that it works, so you can stop and come back, and a step that stops
working (the tunnel is down, say) loses its tick.

- **The token.** The button opens Cloudflare's own form with the DNS permission filled in.
  Cloudflare has no way to fill in the tunnel permission, so the page says what to add. The token is
  tried before it is kept: a wrong one never replaces one that works, and the page names the
  permission that is missing.
- **Certificates.** Bottleship's addresses in Caddy get a certificate Caddy makes itself
  (`tls internal`), and the tunnel is told to accept it. Visitors get Cloudflare's. If your Caddyfile
  has `acme_dns`, or your extra lines for Bottleship's address have their own `tls` line, those are
  used instead. Someone who opens the address straight from Caddy at home sees Caddy's own
  certificate. Switching to **Off** or **Direct** gives Caddy its public certificates back.
- **Starting the tunnel.** One paste for Podman (it writes a service file that starts again after a
  restart) or for Docker. Both look up the network of the container called as in Caddy's address.
  The container, its file and its service are called `bottleship-cloudflared`, so a `cloudflared` you
  already run for something else is left alone.
- **While you are online**, step 2 can't be changed: until the tunnel is connected, visitors and you
  would meet a certificate no browser accepts. Take Bottleship back to your home network first. The
  Proxy page sends you to these steps too, once Caddy makes its own certificates.
- **An address of its own.** Step 5 only trusts an address that is the tunnel's alone. If
  `cloudflared` reaches a Caddy container through a published port, Caddy sees the container
  network's gateway, which everyone at home shares; give Caddy's container name in step 2 and run
  the new command instead. A container can get another address when it starts again: the step then
  loses its tick, and everyone shares one address until you press **Trust this address** again.
  Bottleship notices it from the next visits, and sends one alert (**Cloudflare needs attention**).
- **The look from outside.** For the last two steps Bottleship opens its own address as a visitor
  would: it asks Cloudflare's public name server (1.1.1.1) for the address, so your home's name
  server has no say, and the visit passes Cloudflare, the tunnel and Caddy. It looks when an admin
  has the page open, in the daily self-test while you are online, and when visits show that the
  tunnel may have another address (at most every 10 minutes).
- Only Bottleship's own address is published by this page. Your other names wait for your yes on the
  Cloudflare page, as before.

What follows is the same by hand, or for Direct.

## Let Bottleship set it up (Settings → Cloudflare)

Bottleship can make the tunnel and its records for you, and keep them right as you add subdomains
and apps:

1. In Cloudflare, make an **API token** (My Profile → API Tokens → Create Token → Custom) with
   only: **Zone · DNS · Edit** for your domain's zone, and **Account · Cloudflare Tunnel · Edit**.
   Under **Account Resources**, include your account: without it the tunnel permission does
   nothing, and Bottleship says the token lacks a permission.
2. On **Settings → Cloudflare**, paste the token, press **Check the token**, then choose
   **Tunnel** and give Caddy's address as `cloudflared` sees it (`https://caddy:443` when both run
   in Docker on the same network).
3. Within a minute Bottleship makes a tunnel called `bottleship-<your domain>`, points each of your
   names at it (only names it doesn't find someone else's record for), and sends each to Caddy by
   its own name. **Show cloudflared settings** gives the service to add beside Caddy, with the
   tunnel's token.
4. Do steps 5 and 6 below (visitors' real addresses, and the tick on the Proxy page).

**More than one site.** When you add another site (Settings → Add site) whose domain is in Cloudflare
too, give the token **Zone · DNS · Edit** for that domain's zone as well. Bottleship finds the zone
by itself, waits for you to agree to the new name on the Cloudflare page as for any name, then
makes its record there. A tunnel only reaches zones in its own Cloudflare account; a domain in
another account works in Direct mode, or with its record made by hand. A domain the token can't
reach is left to you, as before.

Bottleship only changes records it made itself (they carry the comment `bottleship: managed`).
Choosing **Off** or **Direct** removes its tunnel records; the tunnel itself stays until you
remove it with **Remove the tunnel**. Stop `cloudflared` first. Cloudflare remembers a stopped
`cloudflared` for a few minutes; Bottleship clears that so the tunnel can go straight away.

**Direct** is the other choice on that page: no tunnel; your names point at home's public address
(not through Cloudflare's proxy, so Cloudflare doesn't see your visits), and Bottleship changes
them when your provider changes your address. It needs ports 80 and 443 forwarded to Caddy.
To find home's address, Bottleship asks Cloudflare and one of ipify, ident.me, ifconfig.me or
Amazon's checkip (the first that answers), and only uses it when the two agree. If your ad-blocker
(Pi-hole, AdGuard Home) blocks all four, allow one of them.

## Steps (by hand)

1. **Set up Bottleship with Caddy first** ([CADDY.md](CADDY.md)), with your domain, and check it
   works at home.
2. In Cloudflare's dashboard, **Zero Trust → Networks → Tunnels → Create a tunnel** (Cloudflared).
   Copy the token it shows.
3. Run `cloudflared` beside Caddy, on the same Docker network (or the same machine):

   ```yaml
   services:
     cloudflared:
       image: cloudflare/cloudflared:2025.11.1
       command: tunnel --no-autoupdate run
       environment:
         TUNNEL_TOKEN: "paste the token here"
       restart: unless-stopped
   ```

4. In the tunnel's **Public hostnames**, add your domain (and each subdomain's name), with the
   service **HTTPS** and the address of **Caddy**, for example `https://caddy:443`. Under
   *TLS*, set **Origin Server Name** to the same domain, so Caddy serves the right certificate.

   **Where Caddy's certificate comes from.** Caddy asks Let's Encrypt for it, and Let's Encrypt
   has to reach Caddy's port 80 or 443 from the internet. With a tunnel it can't: the name points
   at Cloudflare, and nothing reaches Caddy from outside. Caddy then tries again and again, and
   the tunnel's HTTPS step has nothing to answer with. (Found in the #394 test on a real
   Cloudflare account.) Pick one:

   - **Caddy's own certificate (simplest).** Add `local_certs` to Caddy's global options (the same
     block as step 5), reload Caddy, and in the tunnel's hostname under *TLS* turn on
     **No TLS Verify**. Visitors still get Cloudflare's certificate; only the hop from
     `cloudflared` to Caddy uses Caddy's own, which is on your own machine.
   - **A certificate from a DNS challenge.** Use a Caddy build with your DNS provider's module
     and give it a token that can edit that zone's DNS. Then the hop is verified normally and
     **No TLS Verify** stays off.

   **Make Cloudflare use https.** In Cloudflare, under *SSL/TLS → Edge Certificates*, turn on
   **Always Use HTTPS**. Without it `http://your-domain` loads without a redirect (Cloudflare
   hands the visit to Caddy over the tunnel, so Bottleship cannot tell it was plain http).
5. **Tell Caddy where the real visitor is.** Every visit now arrives from `cloudflared`, so without
   this all visitors look like one address: one person's wrong passwords lock out everyone behind
   the tunnel, and "Admin signed in from somewhere new" can't tell anyone apart. Cloudflare puts
   each visitor's real address in a line called `CF-Connecting-IP`. Caddy should only believe that
   line from `cloudflared` itself, or anyone could type a made-up address into it. Two ways:

   - **On Settings → Proxy (easiest).** After a few visits through the tunnel, the section
     **Visitors behind a Cloudflare tunnel** shows the address they arrive from and offers it.
     Press **Save and send to Caddy**. Bottleship's file in Caddy then takes the visitor's address
     from `CF-Connecting-IP` for visits from that address only. Everyone else, including someone
     at home who types the line themselves, keeps the address Caddy sees. **Stop using the
     tunnel's addresses** on the same page undoes it. This covers Bottleship, its sites and
     subdomains, and the apps behind its sign-in. In your own blocks in the Caddyfile, add
     `import bottleship_tunnel` and use `{bottleship_visitor}` where you'd use `{client_ip}`.
   - **In Caddy's global options**, for everything Caddy serves:

     ```
     {
         servers {
             trusted_proxies static <the address of cloudflared>
             client_ip_headers CF-Connecting-IP
         }
     }
     ```

   Either way, the address must be the one Caddy sees `cloudflared` arrive from, and it should not
   change:
   - If `cloudflared` runs on Caddy's own computer (not in a container), point the tunnel at
     `https://127.0.0.1:443` and use `127.0.0.1`. Then only that computer is trusted, not your
     whole network.
   - In Docker, give the `cloudflared` container a fixed address on the network it shares with
     Caddy (`ipv4_address` in Compose). Otherwise it can get a new address when it's made again,
     and the tunnel's visitors are back to sharing one address. Settings → Proxy then shows the
     new address, so you can save it again.

   To check it works, sign in from a phone on mobile data through the tunnel. The activity log
   should show the phone network's address, not Caddy's.

6. On **Settings → Proxy**, tick **"A proxy stands in front of my Caddy on purpose"**.
   Visits through the tunnel never count as "home", which is right: they come from the internet.

## Alternatives that don't show your traffic to anyone

- **Forward a port on your router** to Caddy (443). The simplest, if your provider gives you a
  public address. Caddy gets real certificates by itself.
- **A small rented server (VPS) with WireGuard**: Caddy runs on the VPS, or the VPS only forwards
  encrypted traffic home. Only you hold the keys.
- **Tailscale or a WireGuard VPN, no public site at all**: for apps only you and your family use.
  Bottleship then counts VPN devices as home if you add their range (`BOTTLESHIP_HOME_NETWORKS`).
- **A self-hosted tunnel** (Pangolin, frp, rathole) on a VPS you control: like Cloudflare's, but
  the server in the middle is yours.

Not yet tested with a real Cloudflare account (noted in issue #29): Settings → Cloudflare, and the
page with the steps, are tested against a pretend Cloudflare that answers as Cloudflare's API
documents.
