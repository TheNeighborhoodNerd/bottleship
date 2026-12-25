# When a whole machine is down

Bottleship's Caddy shows visitors "The ship is down" when Bottleship or an app stops answering. That
page comes from the machine itself, so when the **whole machine** stops (power, a crash, a dead
disk), visitors get a browser error instead. This guide puts a second, tiny machine in front to
show the same page, and to hand traffic back when the first one returns.

The stand-in is plain Caddy serving one static file. It is never the program that holds the
container socket, has no sign-in and no data, so it can't be used to reach anything.

You need a second always-on machine. A Raspberry Pi, an old mini PC or a small rented server is
plenty. Pick one of the ways below.

## The page

On **Settings → Host settings**, choose **Download the stand-in page** (`ship-down.html`). It is one
file with its look inside, so it needs nothing else. Put it on the stand-in machine as
`/srv/standin/index.html`.

The stand-in's Caddyfile (`/srv/standin/Caddyfile`). It answers every address with the page and a
503, so search engines and uptime tools see an outage, not a page that moved:

```caddy
:80 {
	header Content-Type "text/html; charset=utf-8"
	header Cache-Control "no-store"
	respond `{file./srv/standin/index.html}` 503
}
```

Run it:

```sh
podman run -d --name standin --restart always -p 80:80 \
  -v /srv/standin/Caddyfile:/etc/caddy/Caddyfile:ro \
  -v /srv/standin:/srv/standin:ro docker.io/library/caddy:2
```

## Way 1: a shared home address (keepalived), at home

Both machines are on the same network and share one extra address. The main machine owns it
while it is up; the stand-in takes it over when the main one stops answering. Point your router's
port forwarding (80 and 443) and your DNS at the **shared** address.

On the main machine (`/etc/keepalived/keepalived.conf`, with `apt install keepalived`):

```
vrrp_instance bottleship {
    state MASTER
    interface eth0
    virtual_router_id 51
    priority 150
    advert_int 1
    authentication { auth_type PASS  auth_pass change-me }
    virtual_ipaddress { 192.168.1.50/24 }
}
```

On the stand-in, the same with `state BACKUP` and `priority 100`. When the main machine goes
down, `192.168.1.50` moves to the stand-in within a few seconds, which answers port 80 with the
page. HTTPS visitors get a certificate warning from the stand-in (it has no certificate for your
names), which is the honest cost of this way; use way 2 or 3 if that matters.

## Way 2: your own outside server over WireGuard

If you rent a small server with a fixed address, point your DNS at it, run Caddy there with your
real names, and send visitors on to your home through a WireGuard tunnel. Caddy there (with its own
certificates) shows the stand-in page whenever the tunnel's far side doesn't answer:

```caddy
app.example.com {
	reverse_proxy 10.8.0.2:443 {
		transport http { tls_server_name app.example.com }
		health_uri /
		fail_duration 10s
	}
	handle_errors {
		header Content-Type "text/html; charset=utf-8"
		respond `{file./srv/standin/index.html}` 503
	}
}
```

This keeps your home address private and gives visitors a valid certificate even when home is
down. It costs a rented server.

## Way 3: Cloudflare Tunnel (the easy way, less private)

If your names already go through a Cloudflare Tunnel, Cloudflare can serve its own error page when
the tunnel is down: **Zero Trust → Networks → Tunnels**, and under **Custom Pages** (or **Error
Pages** on your domain) upload the stand-in page. It is the least work and needs no second machine,
but Cloudflare then sees your visitors' traffic, which is the trade this guide's other ways avoid.

## Testing it

Stop the main machine's Caddy (or unplug it) and open your address from your phone on mobile data.
You should see "The ship is down" with status 503, and your real site again within a minute of the
main machine returning. Do the test once before you need it.
