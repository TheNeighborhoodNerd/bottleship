# The network map

**Settings → Network settings** shows the devices on your home network: what your router (OpenWrt), your
UniFi controller, Pi-hole, and Ghostship on your machines can see. It draws them as a map (the internet,
your router, then switches and access points, then everything else) and lists them in a table.
On the map, solid lines are cables and dashed lines are Wi-Fi: the devices on an access point, and an
access point that reaches the rest of the network over Wi-Fi (UniFi says which). Offline gear is
greyed and says "offline" beside a dot. Drag the map to move it (the mouse wheel scrolls the page, it does
not zoom), pinch or use the Zoom buttons to zoom, click a device to open its box into a tall card with all that is known about it (**Open details** on
it opens the side panel; click the card again, click the empty map or press Esc to close it), and press
the minus on a switch to fold the devices under it. The plain list of the same devices is under the map,
and is what you get with JavaScript off.

## Group by network, kind or place

Above the map, **Group by** chooses how it is drawn. **Uplink** is the map of what plugs into what.
**Network** puts each network side by side across the page, by the name and VLAN UniFi gives
("IoT, VLAN 20"), or, without UniFi, by address range ("192.168.1.x"). **Kind** and **Place** group
the same way by a device's kind or the place you gave it. Inside each group, devices sit in roles:
gateway and gear, servers and storage, computers, TVs and media, printers, phones and tablets, and
other devices, each folding on its own. A device's role is the type you chose for it on My
diagram, or else what the network says it is. Click a device to open its card across its group:
its hardware address, network, what it says it is, which ports answer (and which app was
recognised), with **Open device** and, for a recognised app, **Add it as an app**. It needs no
script. (This follows Scanopy's logical view; see THIRD-PARTY-NOTICES.md.)

## Workloads

The **Workloads** tab shows what runs on each paired machine, one card per machine across the
page: its processor, memory and fullest disk now, then its containers (running first, with the
port each publishes), each opening its own page. A machine shows its containers only if it allows
`containers`. With a Proxmox connection, its VMs and LXC containers show too, inside the card of
the machine that is their Proxmox node (matched by host name); a node that isn't a paired machine
gets a card of its own. They are asked from Proxmox each time you open the tab. A machine that allows `vms` also shows the
virtual machines libvirt lists on it, under **Guests** in its own card (see [Virtual machines on a libvirt
host](#virtual-machines-on-a-libvirt-host)). (This follows Scanopy's workloads view; see THIRD-PARTY-NOTICES.md.)

## Scan

The **Scan** tab lists the machines that sweep the network (their host allows `sweep` and names
its subnets; see GHOSTSHIP.md), each with its subnets, its last run, the run's progress and time
left, and **Scan now**, which asks it to sweep at once instead of waiting for the hour. A machine whose host also allows `services` has **Full scan** as
well: the same sweep and names, then the service check (see [Which devices answer, and waking
one](#which-devices-answer-and-waking-one)) at once instead of waiting for its day. History says
which runs were full. Below,
**History** shows the last runs: when, how long, how many addresses, how many devices answered,
how many were new, and any warnings. **Subnets** groups the devices by subnet with how full each is,
and **VLANs** by the VLAN a network controller reports; opening one shows its devices in a panel
over the list. Scan now is greyed while a run is going, while the machine is offline, and for an
older Ghostship that can't scan on request. Only an Admin or Co-Admin signed in with two-factor can press it,
and a Co-Admin can't on a machine the Admin added. (This follows Scanopy's scan screens; see
THIRD-PARTY-NOTICES.md.)

## Find on the map

The box at the top right of the map (press `/` to jump to it) searches every device's names,
addresses, hardware address, maker, model, and the services and ports it answers on. Each result
says what matched. A port is matched by its whole number. The up and down arrows step through the
results and move the map to each; a device folded away is unfolded. One hidden by the **Show**
filter is listed too, and choosing it shows everyone. The box is on the drawn map only, not on
**Group by** or a shared link.

A device's details list what it is connected through and what is connected to it. In the map's
side panel those open in place, with **Back**. While the map shows the past, the details are
still today's, and say so.

## Layout

**Tree / Rings**, at the lower left of the map, chooses how it is drawn. The tree runs down from the internet and is the default; rings put the router in the middle. The choice is saved for your account.

A large network is drawn compactly in either: only names under devices, so open a device for its Wi-Fi name and signal.

## Show internet traffic

Turn on **Show internet traffic** to see **how much** each device uses, not only which one. Every link
shows download (blue) and upload (violet); the busier the link, the thicker it is drawn and the faster
it moves. Under each device is its rate in words ("↓ 1.5 MB/s, ↑ 508 KB/s"), so
colour is never the only sign. A card on the map shows the internet's own rate and a little trail, and
**Who is using the internet** ranks the devices by share; point at one and the whole path from the
internet to it lights up.

The numbers come from the router or controller itself: each device's own uplink counters, which add up
to the line to the world. They update every five seconds while the switch is on and the page is open.
A UniFi OS console connected with an API key is asked this often; a classic UniFi controller that has to
sign in on every read keeps its five-minute numbers. A source that doesn't report rates draws the map
without them and says so.

An **OpenWrt** router counts bytes instead of saying a rate, so Bottleship reads the count twice and
works the rate out from the difference: for the line to the internet, and for each device on the
router's own Wi-Fi. The first reading after you open the page has nothing to compare with, so the
numbers come a few seconds later. OpenWrt keeps no count for a single device on a cable: those are on
the map without a rate. While the page is open Bottleship stays signed in to the router with one
session, instead of signing in every few seconds. It asks the router only for what gives a rate
(names and leases stay with the five-minute look). If the router restarts, the next reading is
missed and the one after signs in again. What the key may not read is left out for ten minutes and
noted once in the log; a key that may read none of it is tried once a minute.

**Flow style**, under the two switches, changes only how the flow is drawn. **River** (the default)
splits each trunk into curved branches filled with drifting grains; in rings and in a large stacked map
it keeps to the straight course, so it doesn't cross other devices. **Lanes** draws each link as two
lanes with dots moving on them. **Comets** puts two fine wires on each link with lights and tails running along them: to the
device on one, back on the other; bigger is more and faster is busier. With **Motion** off, or your
device's less-motion setting, nothing moves and arrowheads or comet tails show the direction. The choice
is kept in your browser, like the two switches.

## History

**Settings → Network settings → Network history** keeps a record on your own server so you can find a
disconnect afterwards: how many days to keep (0, the start, records nothing), and a button that forgets
it all. Every five minutes it notes which devices went away or came back and how much the internet line
carried. The bar under the map shows the last 24 hours: blue where it has a reading, orange where
something went away, light blue where it came back. Press a place on the bar (or use the arrow keys
on it) to see the map as it was then, with "Back to live" to return. History is never sent anywhere,
and forgetting a device forgets its history.

**Share this map** makes a link for someone without an account: a read-only drawing of what is connected
to what. It stops by itself after 1, 7 or 30 days, and **Remove** stops it at once. It can have a password
of 8 characters or more; five wrong tries make that visitor wait 15 minutes. Device names are on unless
you turn them off, and then it says only the kind. A name that holds an address, such as `192-0-2-7`, is
never shown; its kind is. Who is online is off unless you turn it on. Addresses, notes, tags, makers, open
ports and traffic are never on it. Anyone who has the link can open it, so send it only to people you
trust with it. While Bottleship is for your home network only, the link works only there. The database
keeps a fingerprint of the link, and a copy sealed with Bottleship's key file for the Copy button.

**Show the map as it was**, above the map, goes to any date and time the history still covers. Devices
that weren't here yet are left out, each device hangs from what it was connected through then, and a
line says what differed from now. **Save this moment** keeps that time under a name, up to 50 of them;
a saved moment goes when the history of its day does. Three things it can't show: connections from
before 0.0.6, which weren't recorded (it says so); devices you have forgotten since; and where a device
was if the network didn't report it.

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

## Analytics

**Network → Analytics** adds up the traffic kept in the network history over the last 24 hours, 7 days
or 30 days: a graph by device, the biggest devices, the busiest hours of the week, and the biggest apps.
Pick a device at the top to see only that one.

- The numbers are estimates: a device's rate is read every five minutes and counts for those five minutes.
- A device's traffic includes what goes between your own devices, not only the internet.
- Routers, switches and access points are left out: what goes through them is already counted.
- Apps are containers on hosts with Ghostship. Which website or service a phone or TV used isn't known.
- It needs network history (**Settings → Network settings**) and a router or controller that reports each
  device's traffic. A gap means nothing was read, not that nothing was used.

## Hardware Map

The **Hardware Map** tab is a canvas you arrange yourself, beside the Map (which draws itself as a
tree). The canvas takes the width of the page with a panel at its right (put it away with **Hide
panel**; the choice is kept in your browser): counts of what is on the map, the devices not on it yet
to add, and the editor of the device you clicked (double-click opens its page). Drag each device
where you want it (or tab to it and use the
arrow keys; Shift moves further), and choose how it is drawn: box, oval, pill or small. Each shows
whether it is online, in words and a shape, never colour alone. A dashed line is a wireless link,
a solid one a cable. Without a pointer or script, every position and style can be set with the
numbers in the panel (every device's editor is listed there when the script is off). It uses the same device list as the rest of the page: nothing is
scanned for it, and forgetting a device takes it off the diagram. Admins only.

Each device is drawn with an icon for its type (router, switch, access point, server, computer,
phone, storage, TV, printer or other), its address in the monospace face, and a colour from the
theme. The type comes from what your network says, or you choose it under **Devices on the
diagram**; the type is also written in words in the node's title, so colour is never the only sign.
A short label (up to 16 characters, such as 1G or VLAN 20) can be put on the line from a device to
the device it connects to. **Zoom in**, **Zoom out** and **Fit** are links, so they work without a
script; with the script a two-finger pinch zooms in steps (the wheel scrolls the page) and a dropped device lands
where you let go at any zoom. **Download as SVG** gives a whole picture of the diagram in the
colours of the theme the site uses now: no scripts, no links, nothing fetched from elsewhere.

Not built yet: a rack view (gear in a rack with cables from port to port).

**Your own links.** In the panel beside the canvas, choose two devices and press **Add link** to
draw a dotted line between them, with a label of up to 16 characters if you like. Use it for wiring
the network can't report. It is your note, not something a router or switch said.

**Tags.** On a device's page, tick the tags it has or name a new one and pick its colour. The
**Clients** list shows them, and choosing one narrows the list and its download to it. A tag no
device has any more goes. Only admins see them.

**Notes.** A device's page has a **Notes** box, up to 1,000 characters. Only admins see notes and
your own links. **Forget this device** removes them, and backups hold them.

## Where the list comes from

Bottleship asks each source every 5 minutes. Add a source on **Settings → Apps**:

- **OpenWrt** (a router running OpenWrt, with its web page, LuCI): the devices it has seen and its
  DHCP leases; the router itself, with its name, model, OpenWrt version and whether the internet is
  up; and the devices on its own Wi-Fi, with their signal and the network they are on, drawn under
  the router. A device that got its address from the router is drawn under it too, unless another
  source (a switch's or an access point's controller) says where it really is: that always wins,
  whichever was asked last. Which port or switch a cable goes to, OpenWrt doesn't say, and a device
  that set its own address stays under "Where these connect isn't known". An OpenWrt box that
  only passes its home network on (its way to the internet goes out through `br-lan`) is drawn as
  an access point with its Wi-Fi devices under it, and its traffic is not taken for the internet's
  (from recorded answers; not tried on such a box). The router's own
  ports,
  which OpenWrt lists among the hosts, are not shown as devices. See "OpenWrt: a read-only user"
  below.
- **OPNsense**, **pfSense** and **MikroTik** (a router with its API turned on; see "OPNsense and
  pfSense: a read-only user" and "MikroTik" below): the devices in its ARP table, and for pfSense
  and MikroTik its DHCP leases too. Added to the app connections
  you may already have for their numbers; a key that can't read the ARP table keeps showing its
  numbers and adds no devices.
- **UniFi Network** (the UniFi Network Server you run yourself, such as the linuxserver container).
- **TP-Link Omada** (its controller; see "Omada: a viewer client" below).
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
5. its **reverse name** from a DNS server on your network (like `nas.home`), found by the same Ghostship.

The device's page says where its name came from, and the table says so under the name.

**Says it is** shows what the device announces over multicast DNS, found by the same Ghostship
that sweeps: printer, scanner, Chromecast or Google Cast, AirPlay, speaker, HomeKit, Philips Hue,
Home Assistant, Matter, ESPHome, computer, Apple device, file sharing, screen sharing or SSH. After
each sweep Ghostship asks once (and again half a second later, as devices miss questions) which of
a fixed list of services the devices on its subnet offer; a device can only answer for itself, and
only the fixed words are kept, never text of its own. On the **Hardware Map** a device nobody gave a type
to is drawn as a printer, TV, storage or computer from it. (The list follows Scanopy's; see
THIRD-PARTY-NOTICES.md.)

**SSH says it runs** shows what a device's SSH server says about itself. The service check
connects to port 22 anyway; it now also reads the one line an SSH server sends first (like
`SSH-2.0-OpenSSH_8.2p1 Ubuntu-4ubuntu0.1`), still sending nothing, and keeps only that line,
checked as plain text. Bottleship names the software and system from Rapid7 Recog's fingerprints
(`OpenSSH 8.2p1 on Ubuntu Linux 20.04`); a line Recog doesn't know is shown as it is. It is the
device's own claim, not checked further. (This follows Scanopy; see THIRD-PARTY-NOTICES.md.)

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
- **has a certificate that is ending**: the certificate it showed on port 443 or 8443 ends in 3
  weeks or less, in a week or less, or has ended. Each step is said once; a renewed certificate
  starts over. Bottleship doesn't renew it: the device, or the program on it, does;
- **answers where it shouldn't** (any device, known or not, once, the first time): the service
  check finds **telnet** open (it sends passwords with no encryption), or a **Docker or Podman API
  on port 2375** that answered `/version` (it needs no password, so whoever connects controls that
  machine), or a **VNC server that offers no sign-in at all** on port 5900 (anyone who connects sees
  and controls that screen). The Docker and VNC ones need `identify` on the machine too, so an open
  port 2375 or 5900 alone is never called one, and a VNC that asks for a password never alerts.
  Many at once are one alert. Remote desktop's sign-in isn't checked, and neither are the other
  ports' answers (printers, cameras, MQTT, UPS monitors);
- **has been away** for the days you choose under **Known devices that go away** (0, the start,
  means never). Each absence is said once. While nothing can look at the network (every source
  failing), nobody is said to be away.

Choose where these go on **Settings, Alerts**. Code plugins never hear them.

## OpenWrt: a read-only user

Don't give Bottleship your router's root password. Make a user that can read the device list and
the traffic counters, and nothing else. On the router (over SSH):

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
       "description": "Bottleship: read the device list and traffic counters, nothing else",
       "read": {
         "ubus": {
           "luci-rpc": [ "getDHCPLeases", "getHostHints", "getNetworkDevices" ],
           "network.interface": [ "dump" ],
           "system": [ "board", "info" ],
           "iwinfo": [ "devices", "info", "assoclist" ]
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

What each right is for:

- `luci-rpc`: `getHostHints` and `getDHCPLeases` are the devices and their names.
  `getNetworkDevices` is the router's own network ports with their byte counters, for the internet
  line's rate.
- `network.interface`: `dump` says which port leads to the internet and whether it is up.
- `system`: `board` is the router's name, model and OpenWrt version; `info` is how long it has been
  running.
- `iwinfo`: `devices` lists the Wi-Fi radios, `info` says each one's network name and whether it is
  an access point, `assoclist` is the devices on it with their signal and byte counters.

None of these shows a password: the Wi-Fi password is in `network.wireless` and `uci`, which this
user may not read.

If you made this user for an earlier Bottleship, it has only the first two `luci-rpc` rights and
the map stays as it was. Replace the file with the one above and run `/etc/init.d/rpcd restart`
to get the router, its Wi-Fi devices and the traffic.

Bottleship takes the bridge named `br-lan` (OpenWrt's own name for the home network) as the router,
and the interface that holds the default route as the line to the internet. Only access points are
read: a radio that joins another network as a client is left out. Tried against a real OpenWrt
25.12.7 in a virtual machine with this user: two devices on cables, one on a simulated Wi-Fi, and
the rights above (changing settings, restarting and reading the Wi-Fi password were all refused).
Not tried on a real router with real radios yet.

## OPNsense and pfSense: a read-only user

The **OPNsense** and **pfSense** apps (Settings → Apps) already show a few numbers from the
firewall. With the right to read its ARP table they also give the network map its devices. Make a
user for Bottleship that can read, and nothing else:

- **OPNsense**: under System → Access → Users add a user, give it only what is listed here, then
  make it an API key (the key icon on the user). The key in Bottleship is `apikey:apisecret`, the
  two parts the download holds.
  - **Lobby: Dashboard** (the version and memory the tile shows).
  - **Diagnostics: ARP Table** (the devices the firewall has seen:
    `/api/diagnostics/interface/search_arp/`).
  - **Reporting: Traffic** (the bytes counted on each interface, `/api/diagnostics/traffic/interface`:
    the rate of the line to the internet for **Show internet traffic**, and which of the firewall's
    ports is the home network's, so it is drawn as the router). It only reads. "Status: Interfaces"
    has the same numbers but may also reload an interface: don't give that one.
  - For DHCP leases, which also list devices that are off: **Services: DHCP: Kea(v4)** if the
    firewall hands out addresses with Kea, or **Services: Dnsmasq DNS/DHCP: Settings** if it uses
    Dnsmasq (the default on a new install). OPNsense has no read-only right for leases: these two
    also allow changing the settings, so **add "System: Deny config write" as well**. With it, the
    key was refused every settings change tried. It can still **restart the DHCP service** (and by
    the same right, probably stop it). If that is too much, leave these two rights off: the map
    then has only the ARP table.
  Leases from the old ISC DHCP server aren't read.
- **pfSense**: with the REST API package (pfSense-pkg-RESTAPI) installed and an API key for a user
  that may read the ARP table and the DHCP leases. Bottleship asks `/api/v2/diagnostics/arp_table`
  and `/api/v2/status/dhcp_server/leases`. For **Show internet traffic** and to be drawn as the
  router it also asks `/api/v2/status/interfaces` (each interface's hardware address and the bytes
  it counted: the one named `lan` is the router, the one named `wan` the line to the internet) and
  `/api/v2/system/hostname`; let the key read those two as well. All are plain reads.

Both are asked with plain reads only (GET). If the key may not read them, the connection keeps
showing its numbers and the map gets no devices from it; look at Settings → Network settings → sources.
With more than one router on the map, the internet line is the one of the router that says its
internet is up or counts its line; a second router behind it that says neither hangs beside it. When two routers both
count a line of their own (two networks, or one router behind the other), the internet figure is
the first one's by hardware address; the other shows its own rate beside it.

OPNsense counts the line to the internet on the interface its setup calls `wan`, and takes the
interface called `lan` for the router's place on the map; with several lines to the internet only
that one is counted, and a firewall without those two names gets no router and no rate. The
firewall's own port is known by its ARP entry that never runs out. A device you gave a fixed ARP
entry on the home network (Interfaces → Neighbors, or static ARP with a DHCP reservation) looks
exactly the same, so with any of those the firewall is not drawn as the router and gives no rate;
no device is ever taken off the list on a guess, which is also why the firewall's own ports stay
on it as devices. It gives no
rate for single devices: its own estimate ("top talkers") takes four seconds to answer and read
about half of the real traffic when tried, so Bottleship doesn't use it. Nothing is drawn under the
firewall, because OPNsense doesn't say what is plugged in where.
IPv6 neighbours aren't read. OPNsense was tried against a real 26.7 in a virtual machine (ARP,
Kea and Dnsmasq leases, and the rights above); pfSense only against the answers its project
documents (its own field names, made-up values, the traffic part from the package's source on
2026-12-24), not against a real firewall yet: its installer now needs an account with the maker.

## Omada: a viewer client

The **TP-Link Omada controller** app (Settings → Apps) gives the network map the controller's
connected gateways, switches and access points, and the clients on them. It uses the controller's
own Open API:

1. In the controller, open the global view, **Settings → Platform Integration → Open API**, and add
   an app: access mode **Client credentials**, role **Viewer**.
2. In Bottleship, add the app connection with the controller's address (usually port 8043) and, as
   the key, `client id:client secret`.

Only the first site the controller lists is read. It was written against the API description of
controller 5.15 and has not been tried with real Omada hardware.

## MikroTik: a read-only user

The **MikroTik** app (Settings → Apps, a router running RouterOS 7.1 or newer) shows the RouterOS
version and board, and gives the network map the devices in the router's DHCP leases (the clients
that hold one now) and its ARP table. With **Show internet traffic** it gives the rate of
the line to the internet too. It uses RouterOS's REST API with plain reads (GET) only, so
make a user that can read and nothing else. In a terminal on the router (WinBox Terminal or SSH):

```ros
/user/group/add name=bottleship-read policy=read,api,rest-api
/user/add name=bottleship group=bottleship-read password=<a long random password>
```

Turn on the web service the API uses, `www-ssl` (HTTPS; give it a certificate first, as MikroTik's
"REST API" page describes) or `www` (HTTP, only on a network nobody else can listen to). In
Bottleship, add an app connection: app **MikroTik**, the router's address (like
`https://192.168.88.1`), and the key `bottleship:` followed by the password you chose. With only
`read`, the user can't change the router even if the key were stolen. Leave out `sensitive`; the
lists don't need it. All three of `read`, `api` and `rest-api` are needed: with `read,rest-api`
alone RouterOS refused every read when tried.

For the map, Bottleship also reads the router's name, its interfaces and its interface lists. The
interface in the list **LAN** is drawn as the router, and the devices with a lease hang under it
(unless a switch's or access point's controller says where they really are). The bytes counted on
the interface in the list **WAN** give the rate of the line to the internet for **Show internet
traffic**. A router set up with MikroTik's default configuration has both lists; if yours has
none, add them (`/interface/list/add name=WAN`, `/interface/list/member/add list=WAN
interface=ether1`, and the same for LAN with your bridge). With several interfaces in LAN the
router isn't drawn (which one is it?); with several in WAN the first is counted. RouterOS gives no
rate for single devices this way, and the devices on a MikroTik's own Wi-Fi aren't read yet.

Tried against a real RouterOS 7.25.3 (the Cloud Hosted Router image) in a virtual machine with
this user, which was refused changing the router's name and restarting it. Not tried on MikroTik
hardware.

## UniFi Network

Make a local admin in the UniFi Network app just for Bottleship, with the **Read Only** role:
it can read the lists Bottleship needs, and UniFi refuses it any change. Then add an app
connection: app **UniFi Network**, the
controller's address (like `https://192.168.1.5:8443`), and that account's user name and password. The
controller uses its own certificate, so tick **This app uses its own certificate** and confirm it.

Bottleship reads the **default** site: your gateways, switches and access points (with what each
connects through), and the clients connected to them (wired or wireless, with the access point or
switch they're on, and the signal).

On a UniFi OS console (Dream Machine, Cloud Gateway), use the app **UniFi OS console** instead,
with an API key made on the console's **Integrations** page; Bottleship reads the same lists from
its Network app. For each wired client, the Clients tab shows the switch port it's plugged into,
and for every client the network (VLAN) UniFi says it is on, like "IoT, VLAN 20"; the device's
page shows it too. OpenWrt's lists don't say which network a client is on, so only UniFi does. UniFi OS Server (self-hosted UniFi OS) isn't supported yet.

## Phones that show up again and again

Phones and tablets usually use a "private" hardware address for each Wi-Fi network, and some change
it now and then. Each new one looks like a new device. To stop that, turn off **private address**
(or "private Wi-Fi address") for your home network on the phone.

## Which devices answer, and waking one

**Service check.** With `services` allowed (in a machine's own `GHOSTSHIP_ALLOW` or with its own code,
like `sweep`), along with `devices` and `GHOSTSHIP_SUBNET`, that machine's Ghostship checks once a
day which devices on its home subnet answer on a short, fixed list of ports: SSH (22), the web (80,
443, 8080, 8443), telnet (23), DNS (53), file sharing (445 and NFS 2049), camera streams (554),
printing (631), MQTT (1883), a Docker API (2375), a UPS monitor (3493), remote desktop (3389), VNC
(5900), and the usual ports of Jellyfin, Plex, Seerr, Sonarr, Radarr, Lidarr, Prowlarr and
Immich. A port that is open is named by its usual use only: it doesn't prove what answers there. It only opens a connection and
closes it again (on port 22 after reading the one line an SSH server sends first; see **SSH says it
runs** above, and on 443 and 8443 after reading the certificate; see **Certificate** below), sends
nothing else, tries at most 20 a second, and never tries other ports or other networks. Each
device's page shows what it answered on. A port not seen for a week is forgotten. Only SSH's first
line and those two certificates are read: of the ports on the list, only SSH and VNC speak first,
and VNC says nothing but its protocol version.

**Certificate.** On ports 443 and 8443 the check also starts the secure handshake every browser
starts and reads the certificate the device shows: who it is for, who issued it and when it ends.
It sends no request, doesn't check who signed it (a home device's own certificate is usually
self-signed, and that is not what this is for), keeps only those three facts, and shows them on
the device's page, with a day of 3 weeks, 1 week and "ended" marked. It needs nothing beyond
`services`, and an older Ghostship that doesn't know it is never asked: the machine's page says it
needs an update. (It reads certificates with the `x509-parser` library.)

**Which app answers.** With `identify` allowed too (the same way,
off unless you turn it on), the daily check also asks each app port it found open one plain web
question, once: Jellyfin's `/System/Info/Public`, the `/Content/manifest.json` of Sonarr, Radarr,
Lidarr and Prowlarr, Plex's `/web/index.html`, Seerr's `/` and Immich's `/photos`, and `/version`
on port 2375 (a Docker or Podman API with no password answers it), on their usual ports only. Ghostship reads at most 32 KB of the answer for three seconds, checks there
whether it names that app, and sends Bottleship only "this port answered as its app"; nothing
of the answer is kept or sent. The device's page then marks that port **Recognised**, so
"Add it as an app" is offered with more certainty. Plain HTTP only: an app behind HTTPS isn't
asked. Taking `identify` away forgets it. (The questions follow Scanopy; see
THIRD-PARTY-NOTICES.md.)

**Many more apps.** With `identify`, a second round after the check asks for the web ports of 286
well-known apps (Home Assistant, Portainer, Proxmox VE, Pi-hole, Grafana, Uptime Kuma, qBittorrent,
Nextcloud, phpMyAdmin, Jupyter, printers and more), 124 fixed ports in all. On each it asks for at most twelve fixed
addresses, one after the other, until an answer names an app; a closed or silent port is left at the
first try. It is paced like the check, never follows a redirect, never signs in, and never asks port
9100, where many printers print whatever they are sent. Twenty of the ports
(443, 8443, 10000 and others) are asked over https, whatever their certificate, since nothing secret
is sent. An app is known by words in its page, or by the page's title, a cookie it sets, its server's
name, the sign-in it asks for or a header of its own (mostly Rapid7 Recog's and Scanopy's patterns). The answer is read on the host (at most 32 KB) and not kept: only the port and the app's name from Ghostship's own list
go to Bottleship, which shows that name in place of the port's usual use, marked **Recognised**, with
**Add it as an app** where Bottleship can connect that app. A port that is open but names no app is
not reported. The round runs on its own after the check, so after **Scan now** the names can take up
to an hour to show. An app's name not seen for a week is forgotten. The list is
`ghostship/proto/src/apps.rs` and `apps/prints.rs`; an app on a port of your own choosing is not found.

**Services that aren't the web.** The same round asks 26 more ports their own protocol's harmless
first step, and names 31 services by it: databases, file servers, DNS, time, mail queues, phone
systems and monitoring agents. Some speak first (FTP, telnet, Checkmk and Beszel agents), and Ghostship only listens. The others get one question about their version or abilities,
such as Redis's `PING`, PostgreSQL's "do you take TLS?" or DNS's `version.bind`; libvirt is asked which
sign-ins it takes, before any of them starts, and LLMNR (Windows' and Linux's name lookup) for the
device's own name. A Docker Swarm manager is known by the certificate it shows, and is sent nothing
after the TLS hello. The time (123) is
asked over UDP, all others over TCP. Then Ghostship hangs up. It never signs in, not even
anonymously, and never changes or fetches anything. Left out for that reason: MQTT, Kerberos, SNMP,
iSCSI, Bacula, IKE and OpenVPN (asking already starts a sign-in or a session), DHCP and TFTP,
printers' ports 515 and 9100, and every industrial-control protocol (Modbus, S7, BACnet, DNP3,
EtherNet/IP, OPC UA, EPICS), where even a question can upset a device. The list is
`ghostship/proto/src/apps/asks.rs`.

**MySQL and MariaDB are never asked (port 3306).** Their server counts each visitor that hangs up
before signing in, per host. That count doesn't run out with time, only a successful connection or a
flush clears it, and at `max_connect_errors` (100 unless changed) the server refuses that host
altogether. A daily visit would get there in about 100 days and lock out every app on the host.

**Tools that ban visitors may count these visits.** The check knocks on over a hundred ports of each
device within seconds, which a firewall, CrowdSec, fail2ban or a router's intrusion protection may
report as a port scan, or ban. A service may also log the short visit: Asterisk notes a failed
request, which its usual fail2ban rule counts, and OpenSSH 9.8 and later briefly holds back a host
that connects often without signing in. These counts run out by themselves and one visit a day stays
under their usual limits, but each **Scan now** is another visit. If you use such a tool, let it
ignore the address of the host with `identify`, or leave `identify` out.

**What was checked against the real thing.** On 2026-12-21, 85 of the 316 names were checked
against the app itself, running in a container:

- web apps: ActiveMQ, Adminer, AdGuard Home, Apache Solr, Audiobookshelf, Bazarr, Beszel, Caddy,
  Calibre-Web, Cloudflared, Cockpit, Consul, CUPS, Dockhand, Domoticz, Drone, Duplicati, Elastic APM,
  Emby, Forgejo, FreshRSS, Gitea,
  GitLab, Glances, Gogs, Home Assistant, Homarr, Homepage, InfluxDB, Jenkins, Jupyter, Keycloak,
  Komga, Kong, Metabase, MeTube, Nagios, Netdata, netboot.xyz, Nexus Repository, openHAB, PeaNUT, phpMyAdmin,
  Pocket ID, Portainer, Prometheus, qBittorrent, Radicale, Rancher,
  Redis Commander, Redmine, Restic, Roundcube, Seafile, Sensu, Sidekiq, Traefik, Tyk, Uptime Kuma, Vault, Wizarr and Z-Wave JS UI;
- services: Apache Cassandra, Apache Kafka, Asterisk, Beszel agent, DNS server, Docker Swarm, File server (SMB),
  FTP server, libvirt, LLMNR, Microsoft SQL Server, MongoDB, NTP server, OpenLDAP, Oracle Database,
  PostgreSQL, RabbitMQ, Redis, RPC portmapper, Salt master, Telnet, Unbound DNS and Zabbix agent.

Every other name comes from published patterns or the protocol's own description and has **not** been
checked against the real app: a current version may answer differently, and is then not recognised.
Of the services those are Active Directory, AMQP broker (other than RabbitMQ), Apple mobile device,
Checkmk agent, File server (NFS), FileZilla Server, LDAP server (other than OpenLDAP) and SIP server
(other than Asterisk).

**Which service answers on the other ports.** With `identify` too, the check also asks four more ports
their protocol's first step, once: a camera stream on 554 (RTSP's `OPTIONS`), remote desktop on 3389
(the first message of the connection), a UPS monitor on 3493 (NUT's `VER`), and VNC on 5900 (which
speaks first with its version). Ghostship reads at most a few hundred bytes for three seconds, checks
that they are that protocol's, and sends Bottleship only "this port answered as its protocol"; the
device's page marks it **Recognised**. It never signs in: nothing is tried on any of them, and MQTT
is left out because even asking means signing in. For VNC, after its version Ghostship answers with
its own and reads the sign-in ways the server offers (RFC 6143), then hangs up without choosing one;
Bottleship is told only whether one of them is "none", which lets anyone in. (The questions follow
Scanopy; see THIRD-PARTY-NOTICES.md.)

**Plugged into.** With `lldp` allowed (in a machine's own `GHOSTSHIP_ALLOW` or with its own code), its Ghostship
asks the machine's own lldpd which switch and port each of its network ports is plugged into, and
the machine's Overview shows it ("eno1 to core-switch, port 7"). Ghostship sends no LLDP and opens
no raw socket: it runs `lldpcli -f json show neighbors` with fixed arguments, for at most five
seconds, and keeps only short plain names (the switch's name and address, its port and the port's
description). It needs lldpd installed and running on the machine (`apt install lldpd`, on by
default after that) and a switch that speaks LLDP; most managed switches do, home routers often
don't. In a container, mount the host's `/run/lldpd.socket` and give Ghostship its group (the host's page
writes both lines; `lldpcli` is in Ghostship's image). After lldpd restarts, restart Ghostship too. Outside one, Ghostship's user needs the socket's group (`_lldpd`, or `adm` on Debian and Ubuntu).
(This follows Scanopy; see THIRD-PARTY-NOTICES.md.)

## Virtual machines on a libvirt host

With `vms` allowed (in the machine's own `GHOSTSHIP_ALLOW` or with its own code; see [GHOSTSHIP.md](GHOSTSHIP.md)),
its Ghostship asks the machine's libvirt (KVM and QEMU) which virtual machines it has, and the
machine's **Overview** lists them under **Virtual machines**: name, state (running, paused, shut
off and so on), processors and memory, and the address the network knows it at. They show on
**Network → Workloads** too, in the machine's own card. Ghostship asked is asked when you open the
machine's Overview, at most once a minute.

It is read only, and libvirt enforces that, not only Ghostship. Ghostship talks libvirt's own
protocol over libvirt's **read-only** socket, `/run/libvirt/libvirt-sock-ro` (or
`/run/libvirt/virtqemud-sock-ro` when libvirt runs as split daemons; set `GHOSTSHIP_LIBVIRT_SOCKET`
for another path), and opens the connection read only, so libvirt itself refuses to start, stop,
change or define anything. It needs no `virsh`, no SSH and no libvirt library. libvirt asks polkit
once for read-only access, which everyone is allowed by default and which takes no password. It asks
only for the list of machines, each one's size and state, and each one's definition, from which it
keeps the **hardware addresses of its network cards**. Names are checked before they are sent: no
control characters, at most 64 characters, at most 200 machines.

libvirt refuses a read-only connection every question about a machine's addresses, and so about its
guest agent. So no address, operating system or host name comes from libvirt. Bottleship finds the
address by the card's hardware address among the devices the network sources already know (the
sweep, your router or controller): a machine shows "Not seen on the network" until one of them has
seen it. A machine that is shut off has no address.

A Ghostship in a container needs the socket mounted in, only that one:

```
podman run ... -v /run/libvirt/libvirt-sock-ro:/run/libvirt/libvirt-sock-ro -e GHOSTSHIP_ALLOW=stats,vms ...
```

(`Volume=/run/libvirt/libvirt-sock-ro:/run/libvirt/libvirt-sock-ro` in a quadlet.) Mount the
read-only socket and not the folder: the folder also holds libvirt's writable socket. libvirt's own
socket stays in place when libvirt restarts. Libvirt makes the socket open to every user on the host
by default; if yours doesn't, Ghostship's user needs access to it. Proxmox is not read this way; it
has its own connection.
(This follows Scanopy's libvirt reading; see THIRD-PARTY-NOTICES.md.)

## Which switch port a device is on

With `snmp` allowed and the switches in a machine's own `GHOSTSHIP_SNMP`
(which is set on the machine only; see [GHOSTSHIP.md](GHOSTSHIP.md)), its Ghostship reads each switch
every five minutes and Bottleship says on a device's page **Plugged into: core-switch, port 7**.
Ghostship reads, over SNMP v2c, the switch's name, its port names, its table of which hardware
address it learned on which port, and which ports lead to another switch (LLDP). It sends only
GET-BULK requests, never a write, only to the private addresses you listed, one switch at a time
per walk, at most 4096 rows from a table and 8 seconds for a switch. It sends Bottleship only short
plain names and hardware addresses; the read password (the community) never leaves the machine.

An address learned on a port that leads to another switch is somewhere beyond it, so it isn't shown
there; read that switch too and the device shows on its own port. What a switch said is kept for a
day. A switch that doesn't answer is left as it was, and the machine's **Overview** says why, in one
sentence with one fix: it didn't answer (wrong address, SNMP off in the switch, wrong community, or
UDP port 161 blocked), it answered with an error, it answered too slowly, or its table of which
device is on which port is empty. Taking `snmp` away forgets all of it.

### The rate at the switch port

While the map is open with **Show internet traffic** on, a device that is alone on a switch port
shows the **rate at the switch port**: what the switch sent out of that port is the device's
download, what it received there the device's upload. It needs nothing more than the above (the
same `snmp` word, the same switches in `GHOSTSHIP_SNMP`, the same read-only community) and a
Ghostship new enough to know the ask; an older one is simply never asked.

- Ghostship reads two more tables, the 64-bit byte counters of each port (ifHCInOctets and
  ifHCOutOctets), and every five minutes the ports' names and speeds. It reads them at most once
  every ten seconds, one reading at a time, whatever Bottleship asks, and only while someone has
  the map open. For a 24-port switch that is about four small requests every ten seconds. A
  switch without these counters, or one that doesn't answer twice running, is left alone for ten
  minutes. Nothing is kept: the counters and rates live in memory only.
- A device gets a rate only when the last port walk (not older than ten minutes) found its
  hardware address alone on a port that leads to no other switch, the address is alone on no
  other port, and no source knows the device as wireless. So with a small unmanaged switch or an
  access point behind a port, where the switch sees several addresses, none of them gets a rate.
  If only one of the devices behind such a port has been heard, the rate is the whole port's and
  is shown on that one device.
- Where a router or controller gives a rate for the device itself, that one is shown instead.
- No rate, never a guess, when a counter went down (the switch restarted), when two readings are
  less than five seconds or more than a minute apart, or when the rate would be more than the
  port can carry.
- Many switches renew their counters only every few seconds. The rate is taken over the last two
  readings to steady it, but with a switch that renews them less often than every ten seconds
  the number still moves around the real one (tried, with counters renewed every 15 seconds:
  197 to 227 KB/s shown for a steady 205; between two readings only it was 170 to 227).

Tried against a Linux bridge with net-snmp's agent standing in for a switch, on a closed network,
with a real Ghostship: not against a real switch yet.

VLANs, spanning tree and the quirks of some makers' switches (TP-Link, Omada, Netgear, D-Link)
aren't read yet, and only v2c is understood, not v3. A switch port that leads to another switch is
only known as such when LLDP is on; without it a device behind that port can show on it, until
the other switch is read too and the device shows on its own port. (It asks for what Scanopy asks for; see
THIRD-PARTY-NOTICES.md. Tried only against a made-up switch, not a real one yet.)

**Waking a device.** A device with Wake-on-LAN turned on can be woken from its page, by an admin
signed in with their second step, through a machine that allows `wake` (Host settings, What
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

A lease outlives a device's stay, so one named only by a lease doesn't count as seen again (the
same for pfSense's and OPNsense's leases): it shows as away, and the "not seen" alert still comes. Its first
appearance counts, so a new device is still alerted. A MikroTik lease says when the router last
heard the client, so it counts from then.

The leases' host names are as private as the rest of this page: only admins see them, and the
Pi-hole tile on a dashboard never shows them. Bottleship doesn't keep when a lease runs out.
Anyone on your network can ask Pi-hole for many leases with made-up hardware addresses, so
Bottleship takes at most 1,000 devices from one connection, as it does for a router's leases.

## Seeing attacks, not only devices

The map shows how much each device uses, not what it sends. To be told when something
attacks your network, run Suricata beside Ghostship: see [SURICATA.md](SURICATA.md).
