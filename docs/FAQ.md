# Frequently asked questions

## Can I just forward the port?

No. **Never forward port 8585 on your router.** Until you finish "Go online" with Caddy,
Bottleship must only be reachable from your home network. Forwarding the port puts the setup
page, the sign-in page and your Admin account on the internet, and it can make every visitor look
like they are at home, so home-network mode can't protect you. To reach Bottleship from outside,
use Caddy: see [Never forward the port](INSTALL.md#never-forward-the-port) and the
[Caddy guide](CADDY.md).

## Where is my setup code?

Bottleship prints it in its log when it starts, in a framed block. Docker: `docker logs bottleship`.
Podman: `podman logs bottleship`. A quadlet: `journalctl --user -u bottleship`. It makes a new one
at every start, so use the newest. Lost it? Run `bottleship setup-code` inside the container.
