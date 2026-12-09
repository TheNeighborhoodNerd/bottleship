# The network map

**Settings → Network** shows the devices on your home network: what your router (OpenWrt), your
UniFi controller, Pi-hole, and Ghostship on your machines can see. It draws them as a map (the internet,
your router, then switches and access points, then everything else) and lists them in a table.
On the map, solid lines are cables and dashed lines are Wi-Fi: the devices on an access point, and an
access point that reaches the rest of the network over Wi-Fi (UniFi says which). Offline gear is
greyed.
Click a device on the map, or in the Clients or Gear list, and its page opens in a panel beside the
map: name it, place it, mark it as known, wake or forget it there. Escape or Close shuts the panel;
"Open the full page" (or a Ctrl or Cmd click) opens the device's own page, as does any click when
JavaScript is off.
You can name each device, give it a place ("Living room"), mark it as one you know, or forget it.
When a device joins that Bottleship hasn't seen before, you get an alert.

With UniFi, a strip across the top says whether the internet is up, how much gear is online and
the traffic right now. The **Clients** tab adds each device's Wi-Fi network or switch port, UniFi's
experience score, its speed down and up now and how long it has been connected. The **Gear** tab adds
model, firmware, clients and uptime. These are the newest report only, never a history.

Only admins see this page. Device names and addresses belong to the people in your home.

## Where the list comes from

Bottleship asks each source every 5 minutes. Add a source on **Settings → App connections**:

- **OpenWrt** (a router running OpenWrt, with its web page, LuCI).
- **UniFi Network** (the UniFi Network Server you run yourself, such as the linuxserver container).
- **Pi-hole** 6, from its device table (each device's hardware address, its addresses and the
  names Pi-hole saw for them, and who made it) and its DHCP leases (see "Pi-hole" below).
  A Pi-hole app connection is a source as it is, with no router integration needed. Devices
  Pi-hole only knows by address (no hardware address) are left out.
- **Ghostship** on a machine, if that machine allows it (see [GHOSTSHIP.md](GHOSTSHIP.md),
  "Finding the devices on your network"). A machine that sweeps also finds names for what it sees.

The first time Bottleship asks a new source, it only learns what's already there, so adding your
router doesn't send an alert for every device at home.

## Names and makers

A device's name on the page is, in this order:

1. **your name for it**, if you gave one;
2. the name a **router, UniFi or Pi-hole** has for it;
3. the name of the **container** at that address, when a machine's Ghostship runs it on a
   macvlan or ipvlan network (the kind that gives a container its own address at home). It comes
   from the container map, so the machine needs `containers` allowed. Bridge addresses are inside
   the machine and never name anything; an address two containers claim names neither;
4. the name the **device gives itself** over multicast DNS (like `nas.local`), found by a
   Ghostship that sweeps;
5. its **reverse name** from your home DNS server (like `nas.home`), found by the same Ghostship.

The device's page says where its name came from, and the table says so under the name.

**Made by** comes from the source if it says (Pi-hole does), otherwise from the IEEE's public list
of hardware address makers, which is kept inside Bottleship (so looking one up sends nothing
anywhere; it's as up to date as your Bottleship). Phones and tablets often make up a **private
address** (its second character is 2, 6, A or E): it has no maker, and the page says so.

## IPv6

A machine's Ghostship with `devices` also lists the **IPv6 addresses** of the devices it already
sees over IPv4, read from the machine's own neighbour table (nothing is sent to find them). At most
three per device, because phones and laptops make new private IPv6 addresses every day; the
link-local ones (`fe80::`) every device has are left out. IPv6 never adds a device of its own.

## Alerts about known devices

Mark the devices you know (on a device's page, **Known**). Then Bottleship can tell you when one
of them:

- **changes its name or maker**: a source now gives a different one than before. That can be
  harmless (renamed, updated) or a sign of something pretending to be it. A name that's just left
  out doesn't count;
- **opens a new port**: the daily service check finds it answering where no machine saw it answer
  before (not on a machine's first check, which finds everything at once);
- **has been away** for the days you choose under **Known devices that go away** (0, the start,
  means never). Each absence is said once. While nothing can look at the network (every source
  failing), nobody is said to be away.

Choose where these go on **Settings, Alerts**. Code plugins never hear them.

## OpenWrt: a read-only user

Don't give Bottleship your router's root password. Make a user that can read the device list and
nothing else. On the router (over SSH):

1. Make the user, and give it a password:

   ```sh
   echo 'bottleship:x:1001:1001:bottleship:/var:/bin/false' >> /etc/passwd
   echo 'bottleship:*:0:0:99999:7:::' >> /etc/shadow
   passwd bottleship
   ```

2. Say what it may read. Save this as `/usr/share/rpcd/acl.d/bottleship.json`:

   ```json
   {
     "bottleship": {
       "description": "Bottleship: read the device list, nothing else",
       "read": {
         "ubus": {
           "luci-rpc": [ "getDHCPLeases", "getHostHints" ],
           "iwinfo": [ "devices", "assoclist" ]
         }
       }
     }
   }
   ```

3. Let it sign in to the router's web API:

   ```sh
   uci set rpcd.bottleship=login
   uci set rpcd.bottleship.username=bottleship
   uci set rpcd.bottleship.password='$p$bottleship'
   uci add_list rpcd.bottleship.read=bottleship
   uci commit rpcd
   /etc/init.d/rpcd restart
   ```

4. In Bottleship, add an app connection: app **OpenWrt**, the router's address (like
   `http://192.168.1.1`), and the key `bottleship:` followed by the password you chose.

If the router asks for anything else, OpenWrt says "Access denied", so this user can't change
your router even if Bottleship's key were stolen.

## UniFi Network

Make a local admin in the UniFi Network app just for Bottleship, with the **Read Only** role:
it can read the lists Bottleship needs, and UniFi refuses it any change. Then add an app
connection: app **UniFi Network**, the
controller's address (like `https://192.168.1.5:8443`), and the key `username:password`. The
controller uses its own certificate, so tick **This app uses its own certificate** and confirm it.

Bottleship reads the **default** site: your gateways, switches and access points (with what each
connects through), and the clients connected to them (wired or wireless, with the access point or
switch they're on, and the signal).

UniFi OS consoles (Dream Machine, Cloud Gateway) and UniFi OS Server sign in differently and
aren't supported yet.

## Phones that show up again and again

Phones and tablets usually use a "private" hardware address for each Wi-Fi network, and some change
it now and then. Each new one looks like a new device. To stop that, turn off **private address**
(or "private Wi-Fi address") for your home network on the phone.

## Which devices answer, and waking one

**Service check.** With `services` in a machine's own `GHOSTSHIP_ALLOW` (it can only be set there,
like `sweep`), along with `devices` and `GHOSTSHIP_SUBNET`, that machine's Ghostship checks once a
day which devices on its home subnet answer on a short, fixed list of ports: SSH (22), the web (80,
443, 8080, 8443), file sharing (445), remote desktop (3389), VNC (5900), and the usual ports of
Jellyfin, Plex, Seerr, Sonarr, Radarr, Lidarr, Prowlarr and Immich. It only opens a connection and
closes it again, sends nothing, tries at most 20 a second, and never tries other ports or other
networks. Each device's page shows what it answered on. A port not seen for a week is forgotten.

**Waking a device.** A device with Wake-on-LAN turned on can be woken from its page, by an admin
signed in with their second step, through a machine that allows `wake` (Settings, Machines, What
this machine allows) and has seen the device on its own network. Ghostship sends the wake packet
to its home subnet's broadcast address (it needs `GHOSTSHIP_SUBNET`, and its container must be on
the host's network, `network_mode: host`: on a Docker bridge network the packet goes nowhere, though
it still says "sent"). At most one wake every 10 seconds and 20 an hour per machine.

## What Bottleship keeps

For each device: the name you gave it, its place, whether you know it, and when it was first and
last seen. For each source, only the newest thing it said (addresses, the name it reported, what
it connects through). There's no history of when someone was at home.

- Devices nobody named, placed or marked as known go by themselves after 30 days unseen.
- **Forget this device** deletes what Bottleship knows about it at once.
- Removing an app connection, or a machine, removes everything it reported.
- The list holds at most 4,000 devices. If it fills up, you get one alert and the page says so.

## Pi-hole

A Pi-hole app connection gives the map two lists:

- **Its device table:** every device that asked Pi-hole something, with the names Pi-hole saw for
  it and who made it (Pi-hole works this out from the hardware address).
- **Its DHCP leases,** if Pi-hole hands out your addresses (Pi-hole's Settings → DHCP): every
  device that got an address from it, with the name the device gave itself ("Robins-iPhone").
  This finds devices that never ask Pi-hole anything. If your router hands out addresses instead,
  this list is simply empty: nothing to set up, and no error on the tile. If Pi-hole won't give the
  leases (a proxy in front of it that blocks them, say), Bottleship skips them and the rest still
  shows.

A device in both lists is one device. Its name and maker come from the device table (the first
name Pi-hole saw for any of its addresses), and the lease adds its name only if the device table
had none. A device that gave no name has none here
(Pi-hole writes `*` for that; Bottleship leaves it out).

The leases' host names are as private as the rest of this page: only admins see them, and the
Pi-hole tile on a dashboard never shows them. Bottleship doesn't keep when a lease runs out.
Anyone on your network can ask Pi-hole for many leases with made-up hardware addresses, so
Bottleship takes at most 1,000 devices from one connection, as it does for a router's leases.

## Seeing attacks, not only devices

The map only learns which devices exist; it never looks at traffic. To be told when something
attacks your network, run Suricata beside Ghostship: see [SURICATA.md](SURICATA.md).
