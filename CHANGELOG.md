# Changes

## 0.0.7 (2026-12-27)

- On a host with more than 50 images, some containers were never checked for updates. Now up to 500 images a host are checked, the ones containers run first.
  Update Ghostship on your hosts to get this.
- **Ghostship's own data is given to no stack, container or volume (fix).** The folder or volume
  with its keys and what the host allows is refused by name, as a folder or anything in it and
  through a link, also with `stack_powers`. A folder above it is refused without `stack_powers`
  (an Edit keeps one the container has while it runs the same and is reached the same way);
  with it, the review says when `/` or an engine's folder is mounted. What runs keeps running, and
  Stop and Remove work; the guide lists what this doesn't cover. Update Ghostship on your hosts to
  get this.
- **A taken container or pod name is refused (fix).** Podman starts a quadlet with `--replace`, so a
  new or changed stack took over a container or pod that already had its name, running or not. Now a
  write, deploy, start, restart or undo is refused and says which name: pick another, or remove the
  old one first. So are two files asking for one name. A file that leaves `ContainerName=` out gets
  `systemd-<unit>`, checked the same. A converted stack still takes over its own compose project's
  containers. If Podman can't be asked, nothing is written or started; where Ghostship's socket is
  Docker's, names aren't checked. Stop and Remove work as before. What a refused change stopped is
  started again. Update Ghostship on your hosts to get this.
- **A compose stack can have a file named `.env` (fix).** Writing one was refused, so Import
  couldn't bring a stack's variables over, and a stack with a `.env` on its host couldn't be
  changed, deployed or removed. Of names starting `COMPOSE_`, only `COMPOSE_PROJECT_NAME` and
  `COMPOSE_PROFILES` are allowed in it. A `.env` on the host that is a link or too big is left as it
  is, and the stack's page says it can't be shown. Deploy from Git still doesn't use a repository's
  `.env`. Update Ghostship on your hosts to get this.
- **Stop and Remove reach every profile of a compose stack (fix).** Containers of a profile that
  isn't on are stopped and removed too. If Compose fails that way, the profiles that are on are
  still stopped or removed, and you're told the others may run. Remove keeps the files while any
  container of the stack is left. Update Ghostship on your hosts to get this.
- **Compose's `$` names are matched more closely (fix).** A `$` followed by any letter counts as a
  name to fill in. Update Ghostship on your hosts to get this.
- **Apps you already had get their icons too (fix).** About a minute after Bottleship starts, then
  once a day, and when **Download app icons** is switched back on, every dashboard app and
  subdomain app with no icon is looked for, so a search that failed is tried again. An app whose
  letter you choose (**Use the standard icon**, or an icon left unticked in an import) keeps it.
  A choice made before this update can't be told from an app that never got one: such an app gets
  an icon once, and choosing the standard icon again keeps it off. For an app that is both on a
  subdomain and on a dashboard, choose it on its tile and in the menu.
- **The picture of the theme in use on Appearance is twice as large (change).** The dashboard in it
  can be made out now, and it no longer touches the themes below it.
- **Appearance shows the Default theme on a filled dashboard (change).** Its pictures were of the
  sign-in screen; they are now of a made-up dashboard with apps, a calendar and downloads.
- **Appearance names the theme in use and shows its picture in your light or dark (fix).** A line
  above the large picture names the theme, with its colour set when one is chosen, and the picture
  is the light or dark side you see, or your device's while you follow it. A theme refused on Apply
  is no longer shown there as if it were in use.
- **The Default theme's light dashboards show the globe (fix).** The solid strip at the top covered
  it. The globe is now a deep shade of the strip's colour with lighter land, in every style, place
  and colour you can pick for it. On a window narrower than 1200 pixels the strip stays plain, so
  the words over it can be read.
- **The Save bar in Settings → General goes across the whole page (fix).** It saves every card
  there, and stood under the last column only. A field reached with Tab is no longer left behind
  a Save bar.
- **What is changing, Update all, a container's page and the Logs menu offer no update for a host
  that isn't connected (fix).** Its containers have no tick and say **Not connected**, **Update** on
  their page and in the Logs menu is off, and they stay under **Needs update**.
- **Status says "check" everywhere (fix).** Its search box and a few messages said "monitor",
  and the **Up** and **Down** filters now start with a capital like **All** and **Paused**.
- **A host that doesn't allow something says so the same way in more places (fix).** The notices now
  name the box to tick under **What this host allows**, by the words beside it.
- **Pages that point you to Activity name it where it is (fix).** The run pages, a shown value,
  an alert and the guides said **Settings → Activity**; **Activity** is in the main menu.
- **Containers → Stacks with All hosts chosen says there are no stacks on any host (fix).** It
  spoke of "this host" when none was chosen.
- **Update Ghostship on several hosts counts right when it stops early (fix).** It said all of
  them had finished while some said **Not started**. It now counts the ones that ran and says how
  many weren't started.
- **The notice on a container's page no longer touches the state above it (fix).**
- **Host settings says a host's state once (fix).** It stood behind the name and again in the
  **State** column.
- **A colour set's Apply button stays inside its box on Appearance (fix).** With a long name, such
  as Genderqueer, it stuck out a little.
- **The hours under the quiet-hours bar are easier to read while quiet hours are off (fix).**
- **The Containers list fits better at 1440 wide (fix).** The search box gives way, so **Columns**
  no longer drops onto a line of its own, and in themes with wide letters headings and states take
  a second line before columns are cut off. Opening **State** closes **Columns**, and the other way
  round.
- **Needs update looks chosen when it is (fix).** Under Containers it turned whitish in Default's
  dark mode and hardly changed in the other themes; it now looks like the chosen host.
- **A Status group's Rename, Move and Delete stay together (fix).** The one you pressed dropped
  under the other two; its form now opens below all three.
- **The tick boxes on Status are level with their rows in light mode (fix).** In Default they sat
  a little high.
- **A check that is down no longer glows green on Status (fix).** In Default's dark mode a row's
  light and edge are red when its check is down, green when it is up, and grey when it is paused,
  not checked yet or in maintenance.
- **A container's page has its heading together again (fix).** The name had moved to the middle,
  away from the way back and the state line. They are one column on the left, with the buttons on
  the right, and can be read in Pirate's light colours.
- **Admins set how Bottleship looks for them in Settings → General.** High contrast, larger text,
  less motion, the colour set and rows a page moved there from the account page, which links to it.
  They are still yours alone, not the site's, and what you chose before stays. Members have them on
  their account page as before, and so does an admin away from home when the admin pages open from
  home only.
- **A pod's name has the same colour as the other names in the Containers list (fix).** It was
  white.
- **The dots beside a theme's colour sets are one small size (fix).** Where you choose your own
  colours they were drawn at odd sizes, some filling the card.
- **Ghostship's own log on the host says more of what Bottleship asked.** A stack written,
  deployed, started, stopped, restarted, undone or removed; a container's hidden value shown; and
  which words went on or off in what the host allows, with the host's code or a passkey. These lines
  give names only, never a value or a file's text. With Docker's usual log, updating Ghostship starts
  an empty one; the guide says how to keep older lines. Update Ghostship on your hosts to get this.
- **Edit of a container keeps its settings (fix).** Edit, **Update**, updating
  several, the update window and **Recreate** keep the settings the form doesn't show. What can't
  be kept is refused by name before anything is stopped, and the container is left as it is; the
  guide ([Containers](docs/CONTAINERS.md)) lists which. On Podman, if something is still missing once the new
  container is made, the old one is put back. Duplicate stays off. Update Ghostship on
  your hosts to get this: until then Edit says it is off there, while Update, Recreate and the update window still work the old way. One limit: Podman doesn't tell the
  sysctls, fixed addresses and device settings of a container made over its interface (docker
  compose on the Podman socket, or Add container in an older Ghostship); an update can't carry
  those over, Bottleship says so when it's done, and they need setting again. On Docker, a MAC
  address set on a second or further network isn't kept.
- **Podman: Update and Recreate take a container out of its pod, and say so (change).** The result
  and the log name the pod. A pod with limits of its own, or one sharing something the container
  would lose, is refused instead. Edit refuses a pod's member. Update Ghostship on your hosts to
  get this.
- **Podman: an image's own health check comes with the new image (fix).** Update and Recreate
  could keep the old image's check, or split the words of a check written as a list. Update
  Ghostship on your hosts to get this.
- **Podman: names from the machine's hosts file (known limit).** A container made again by Edit,
  Update or Recreate doesn't get the names in the machine's own hosts file. If it needs one, add
  it as an extra host.
- **Containers that share an image tag can all be updated on Docker's newer image store (fix).**
  Once the first had been updated, the others could be refused as built on that machine. Update
  Ghostship on your hosts to get this.
- **The update window doesn't try a version again that had to be put back (change).** It waits for
  a newer one, or until you press **Update**.
- **Landing page and homepage are one screen, in two parts.** Settings → Landing and homepage: what
  people see before signing in (off, or a page you choose or make in one click), and where each
  rank arrives afterwards. A new site's admin arrives on the homepage and is asked there to choose
  one. Choices already made stay as they are; a site that had kept every default is asked once.
- **A Welcome page no longer lists itself (fix)** under "Help and information".
- **A half-done update is put back without a restart (fix).** When the engine stopped answering
  during an update, the old version could stay set aside until Ghostship reconnected. Ghostship now
  keeps trying, and leaves alone a container you have renamed or replaced since, or started by hand
  while it was set aside. A second report from a host soon after another is shown too.
- **Ghostship stops when told to (fix).** It ignored the stop signal, so every restart, update and
  shutdown of its host waited 10 seconds and then killed it. It now stops at once. While it is
  adding a container, loading an image, or changing a stack, a disk, a network card or an account, it
  starts nothing new and gives that a few seconds to end first.
  What doesn't end in time is said to be cut short. Ghostship removes the helper a cut-off Compose
  stack change leaves: it looks when it starts, a minute later and ten minutes after that.
- **A homepage you upload is open to the people you pick it for.** Pages you already have keep
  their access; change it under Pages.
- **Images, Volumes and Networks fit the window (fix).** A long image name or digest no longer
  runs over the columns beside it, and the page no longer scrolls sideways.
- **Updates that can't be made from here say so properly (fix).** The reason under a container is no
  longer cut off mid-word (the host needs the new Ghostship for this), and **Update all** is offered
  only when something waiting can be updated from here.
- **Container updates can all be done under Containers.** **Needs update** now has each host's last
  check, update window and **Check now**, folded into one line; **Update in the window** beside
  **Update**; and under a row the volume warning or why it can't be updated from here. The State
  menu can list only those that can't. Hosts → Updates still works as before.
- **A nightly Bottleship gives new hosts the nightly Ghostship (fix).** The start file and commands
  on the pairing page named `ghostship:latest`, the last release, so a new host was told to update
  right after pairing. A host that is already paired keeps the `latest` or `nightly` its own file names; where Bottleship
  can't read that file (with Docker, for one), the command follows Bottleship's own.
- **Updating containers stays in Containers (fix).** The progress page, merged logs, images,
  volumes, stacks and the container forms were marked as Hosts or Settings in the menu. They now
  keep the Containers menu, and the way back leads to the list you came from, with its host and
  filters. The Containers tab on the Hosts page takes you to Containers itself.
- **The Podman steps need Podman 4.6 or newer (fix).** The guides and the setup script said 4.4, but
  the quadlet has a line that only 4.6 and newer understand.
- **Get more themes is up to date by itself.** Opening Settings → Appearance, any tab, asks the themes' site for its list behind the page, so a new theme shows without a Bottleship update (before, a list was used for 5 minutes). When the site can't be reached or its list is refused, **Get more themes** says so and shows the list from before. Bottleship asks only then, and when you press a button under **Get more themes**.
- **Choose how many rows your lists show, "All" included.** Under "How Bottleship looks for me", "Rows a page in lists" sets where every list with rows a page starts: 10, 25, 50, 100 or All, or each list's usual. "All" is also a choice under the lists, where it changes only that view.
- **The delete question names your own web page check (fix).** Where a site, app or connection has the same address as a web page check of yours, the question now says that yours goes too.
- **Importing again makes no doubles (fix).** After you deleted a check, the same Uptime Kuma file made a second app. An app that is here already is now left as it is, and the Kuma, Beszel and Homarr imports name the addresses that stay unchecked because their check was removed or their app is on no dashboard, with the way to **Removed checks**.
- **Status shows 100 checks a page; a bigger group stays whole.** That is so also for someone who chose All: with hundreds of heartbeat lines the page took many seconds to open. Every other list keeps All.
- **Pages keep answering while the database is busy with a long write (fix).** Everything waiting to
  be saved is still saved, in the order it came.
- **New stack and Add app are back (fix).** Under Containers → Stacks, each host that lets
  Bottleship write stacks has the two buttons again, also before it has any stack. They went
  missing when the host's Stacks tab moved there.
- **The search box on Containers → Stacks searches (fix).** It opened the list again without the
  words typed. A search on one host now stays on that host.
- **Name boxes check what you type again (fix).** Current browsers rejected the rule on the stack
  name and template key boxes and so checked nothing before sending. The server refused bad names
  all along.
- **Each app's form shows just the boxes it takes**, under the app's own names (API key, token,
  user name and password), with where to find them. Where an app asks for nothing unless set to,
  they stay folded under "It asks for a sign-in". Connections you have saved keep working.
- **A second way to sign in for seven apps.** qBittorrent, Gluetun and WUD take an API key as well
  as a name and password; Grafana, Komga, Paperless-ngx and pfSense take a name and password as
  well as their key, under "Use a name and password instead". Tried against the real app:
  qBittorrent 5.3.2, WUD 9.11.0 and Grafana. Gluetun, Komga, Paperless-ngx and pfSense follow
  their documentation or source and are not tried against the real app yet.
- **Update Ghostship from Bottleship.** A host's page has an **Update Ghostship** button, and the Hosts
  page one for every host with an older version, one at a time. The host downloads the newest version for
  the tag it already uses, never an older one, and restarts Ghostship; if that can't reach Bottleship
  within 5 minutes, the old one is put back. The page shows each step and how it ended, also after a
  reload or a restart. New hosts have it with "Look after my containers"; one you paired earlier needs
  one last update by hand, then its own Ghostship code. Tried on throwaway test machines: Podman on
  Ubuntu (root and rootless quadlet, and `podman run` as root), Fedora with SELinux (root and rootless
  quadlet), and Docker (with and without Compose). Not tried: `podman run` or Docker in your own
  account, or a host in everyday use.
- **A missing login is named.** A Homarr import brings no keys: its last page now links each app to
  its own form, and a dashboard item tells an admin which app needs what.
- **An update shows its progress.** Update, Recreate, a compose or quadlet stack's Deploy (also
  the editor's "save and deploy") and updating several containers open a page with a block for each
  one: every part of the image being downloaded, the step it is on, and the engine's words under
  "Show details", kept after a failure. A quadlet stack's Deploy now downloads the images the host
  lacks before it starts the units. It takes a Ghostship of this version on the host.
- **A number an app leaves out is missing, not 0 (fix).** A dashboard graph (Pi-hole, qBittorrent) fell to 0 when the app answered without the number; now nothing is kept for that moment, and a longer stretch shows as a gap. The same goes for the totals on app tiles, their history and alerts: a tile whose main total is missing now says the app can't be read, where it showed 0. Zeros already saved stay as they are.
- **The bell says which app or host an alert is about, and opens it.** Several under one title are
  all named, each a link, and deleting them together asks first. Today's alerts show only the time.
- **A cut alert can be read in full in the bell (fix).** Where a line doesn't show the whole message, "Whole message" opens it there and on a dashboard's Alerts item, for members too. The item waits with new alerts while a message is open.
- **A narrow Alerts item on a dashboard offers "Whole message" for shorter alerts too (fix).** One cell wide, it could cut an alert of under 60 characters with no way to read the rest.
- **Dark logos on dashboards show properly in light mode (fix).** A mostly black logo could look washed out or disappear.
- **A user name box and a password box.** Apps that sign in with a name and a password (NZBGet,
  qBittorrent, Frigate, FreshRSS, UniFi, Nextcloud and others) no longer take both in one box as
  `name:password`, when you connect one or add its tile. Connections you have saved keep working.
- **The key's hint is the chosen app's own.** Where an app has its own words for where to find its
  key, they replace the general line instead of following it. For NZBGet the form says it has no
  API key and where its restricted user is set.
- **The heartbeats on Status move again when there are more than 20 checks.** However many there
  are, they all move; a device that can't keep up draws fewer pictures a second instead of
  standing still. **Less motion**, on the device or on your account page, keeps them still, and
  they keep their colour then.
- **Groups on Status use the whole width of the page**, with cards as wide as everywhere else. Checks
  without a group have a heading of their own, **No group**, when there are groups.
- **Groups on Status are a board.** A panel per group and one line per check, down ones first, with
  "7 of 8 up" in the heading; checks in no group come last under **No group**. Groups can sit inside
  groups. Add, rename, order, nest and delete them on the page; move checks by ticking them and
  choosing **Move to**, or by dragging. Deleting a group moves its checks and groups up a level, and
  there can now be 200 groups. The list comes in pages of 100 checks that never cut a group in two.
  A maintenance time on a group also covers the groups inside it, and the Uptime Kuma import keeps
  Kuma's groups inside groups. Without any group the list looks as before.
- **The heartbeats on Status beat half as fast**, about one every two seconds.
- **Plugins can name a line's small graph and set its scale.** Two optional line settings, `graph_name` (in place of "The last 24 hours") and `graph_least_top` (50 without it), so a graph of small numbers, such as five birds in an hour, isn't drawn flat. Files and dashboards that don't use them are as before.
- **Type Jellyfin's address and key once.** When you save Jellyfin sign-in with a key, Jellyfin is also set up under Settings, Apps, where dashboards, invites, account requests and Status use it. If your sign-in is already set up, type the key there once more. A key you type for sign-in replaces a different one saved under Apps for the same address, and when sign-in moves to a new address with a new key, the app at the old address moves with it (unless you confirmed its certificate). If you remove the app, it stays removed until you type the key in sign-in again. It works that way round only: saving a key under Apps never turns sign-in on.
- **A new dashboard widget uses the app you already connected.** Leave the address and key empty: if one of that app is connected, it reads through the one saved under Settings, Apps. With several, it takes the one at the item's own Address, or asks you to choose.
- **A host no longer reports an old warning again after Bottleship restarts.** The alert about the time a host couldn't reach Bottleship now leaves out disks, sensors and containers you were already told about, unless they got worse. New ones and worse ones are still in it; a warning that came and went meanwhile is, as before, only in the activity log. Disks and sensors are judged by the limits set for that host, and a new one isn't alerted a second time by the next reading.
- **Jellyfin's newest films and series come quicker (fix).** On a big library the read could take longer than Bottleship waits for an answer; it now asks Jellyfin for less.
- **Apps get their icon, and keep it (fix).** Every way of adding an app now looks for its icon, and so does renaming or moving one that has none: in the icon library by the app's name, then the app's own favicon. That includes **Add a tile** and sites found in Caddy, which never looked. Saving a tile's form no longer throws away an icon that was found. If there is none, the first letter stays, and **Get its icon** on the app tries again and says why. An app that has an icon keeps it, and an import's unticked icons stay off. An app on a subdomain and the same app on a dashboard share one icon. The search runs behind the page, so saving an app never waits for it. With **Download app icons** off (Settings, General), nothing is asked. An app you chose the standard icon for keeps its letter when you rename or move it. (#673)
- **The pairing page lists `docker ps` too (fix).** "How do your apps run?" offers Docker, but its commands only asked Podman.
- **Imports say at the start that they need two-factor (fix).** Signed in with a password alone, the Uptime Kuma and Homarr imports took the file first and said so afterwards, so you had to upload it again. Import and the Uptime Kuma page now say it before you choose a file, for every choice that needs it.
- **Clicks right after a page opens are no longer lost in LibreWolf (fix).** They landed on the animation from page to page, for up to a second. The animation is the same.
- **"Less motion" on the account page also stops the animation from page to page (fix).** It hid the movement, but clicks were still held back for about half a second.
- **In Chrome, Edge and other Chromium browsers, a click right after a page opens reaches links, tabs and menus (fix).** It was lost on the animation from page to page; now a press ends that. A button that does something, a list or a text field needs a second click.
- **App tiles too small for a name show the picture alone, larger, in every theme (change).** Only Default did; other themes cut the name to a few letters. The name is still read out and shows when you point at the tile.
- **One container Podman hasn't tidied up no longer hides the whole list (fix).** After a container
  ended, Podman can call it "stopped" for a while, or for good if tidying up after it failed. A host
  then showed "could not read the containers". It now lists as exited. Update Ghostship on your hosts
  to get this.
- **Updating an app that uses keep-id works (fix).** In Podman in your own account, a container made
  with `--userns=keep-id` couldn't be updated or recreated: Podman refused the new one and the old one
  came back. A container with its own user ID mapping (`--uidmap`) still can't be made again here: it
  now says so before anything stops. Update Ghostship on your hosts to get this.
- **An update is no longer undone when the link to Bottleship drops (fix).** In 0.0.6 too: if the link dropped during an update, the old version could be put back although the new one was fine. Ghostship now leaves a running update to end by itself, and a result that may have gone into the dead link is sent again when the link is back. Update Ghostship on your hosts to get this.
- **The end of an update reaches the page that asked for it (fix).** After a Ghostship restart in the middle of an update, Recreate or Edit, the page stayed at "Working" and no alert was sent; Bottleship is now told whether the old version was put back. A result can no longer end a later update of the same container, and one sent twice is written down once. Update Ghostship on your hosts to get this.
- **On Podman, an update that is put back says why in plain words (fix).** When the new version stopped right away, the reason could be an unreadable engine error.
- **A failed start or update no longer confuses the mark for a newer image (fix).** When a container's image was downloaded but the container then didn't start or was put back, others on that image could read as out of date for a day; that is now put right for Add, Edit, Recreate and Update. When nothing was downloaded, a correct mark stays.
- **The mark for a newer image stays right on Podman 5 (fix).** This is about images whose registry Ghostship can't ask, where it goes by the timer's file. After a restart of Ghostship, a time without that file, a stopped quadlet or an Edit to another tag, a container already updated could say again that a newer image waits.
- **An update that is put back while Ghostship checks for newer images no longer hides the mark later (fix).** On Podman 5, for images whose registry Ghostship can't ask, a container made again on its old image could lose a correct mark until the next timer file.
- **An app's own icon is still tried where the icon library can't be reached (fix).** Behind a firewall that drops outgoing traffic, waiting for the library used up the whole search. It now gets 6 seconds at most and is asked only until it first fails to answer. (#673)
- **A container that never answers no longer holds up its host's pages (fix).** They could wait half a minute, again and again.
- **One silent container no longer costs the others their image names (fix).** On Docker, those after it showed as protected.
- **A container made from an image's full name gets the mark for a newer image (fix).** On Docker, one made from `docker.io/library/nginx:alpine` never did.
- **A port Docker picked stays picked by Docker (fix).** Edit and Duplicate fixed the number the container happened to have. The new one is now set up as the old one was, ranges too.
- **No ports listed for a container on the host's own network (fix).** It publishes none, and Edit wouldn't save until they were taken out.
- **Editing on a Podman host no longer closes a port to IPv6 (fix).** It happened while the host hadn't said yet which engine it has.
- **Copies made for an import are also cleared when Bottleship or Ghostship starts.** They were already deleted once read.
- **Ghostship's own log on the host also says when an app's file was copied for an import**, from which container and how it ended.
- **Importing the database of an app that is running waits for a quiet moment (fix).** This is about apps that keep no separate file of newest changes. If the app keeps writing, the page says to try again.
- **The Network pages name every app that can list your devices (#682).** With nothing connected they said to add an OpenWrt router, as if UniFi and others weren't supported. They now link to each one, say which UniFi entry is for a controller you run yourself, and that a plain modem needs no connection.
- **An app card with graphs starts tall enough to show them.** Adding an app widget from a dashboard's form now picks its height by itself (Automatic), and the board editor gives a new app card the same room, so graphs and longer lists aren't out of sight until you resize. A height you choose stays yours, and cards already on a board don't change.
- **Leaving the page during an import from a host ends it there too (fix).** The host removes its copy right away. Imports and image downloads and uploads no longer wait for each other, and a slow one that is still going keeps its place.
- **A long import from a host, or a big image to download, is no longer stopped after a minute (fix).** The page now waits while the host is still copying.
- **A file that is too big for its import says so (fix),** with the most it takes, the file's size if known, and what helps. It said the copy wasn't whole, or that it was the wrong file.
- **Every check can be deleted (fix).** A check that came from a dashboard app, a connection or a site, including the ones an Uptime Kuma import made, was refused. Now it goes, the app stays, and **Removed checks** can turn it on again. A web page check of your own at the same address goes with it, however the address is spelled. Ticking many checks now pauses, resumes or deletes all of them, not only the first 64. Taking an app off its last dashboard stops its check, unless something else shows it (the public status page too), and keeps the history for 30 days. One app is checked once: not also at the address a click opens when it has an address to check, and not twice because an address is spelled two ways. Where two checks become one this way, the one at the address that is checked stays with its history, and takes over the other's place on the status page, group, tags, alert choices and how often it is asked. Two spellings of one address also share accepted codes, health page and proxy; the address a click opens keeps those to itself, as it is often another server. A pause on the other one is not carried over, so the check that stays keeps running; pause it again if you want it quiet. Connections to public services (weather, GitHub releases and the like) are no longer checked unless they already were.
- **A host AppArmor blocks is told so (fix).** On Ubuntu, AppArmor can keep Ghostship off systemd and the system bus. The host's page now shows the one line to add, in place of the system's error text, and the warning stands wherever Update is offered. See [the guide](docs/GHOSTSHIP.md#apparmor-ubuntu-and-the-system-bus).
- **A new Ghostship file keeps what the host has (fix).** Its data stays where it is and Podman goes on updating it, so the host stays paired; settings of your own that the new file leaves out are listed, variables both files set are named so you can compare their values, and where Bottleship can't read them the page says so before you replace yours.
- **The list for several containers at once can be read (#684).** Host names no longer break inside a word, a long error shows its start with the whole of it behind "Show details", and when every container was refused for the same reason that is said once above the list. A host's message is now kept up to 1000 characters, not 300, so it no longer stops mid-word.
- **Stop, Start and Restart come back to a page that says what happened (fix).** Stopping a container systemd runs could land on "Page not found". Its page now has it as stopped, with Start.
- **A host without NetworkManager or AccountsService says so in plain words (fix).** It showed the system bus's own error text.
- **The Add form no longer waits long for a slow host (fix).** Where the engine wasn't known yet, the blank form could wait half a minute to hear it; it now opens after a few seconds.
- **Pods are groups in the Containers list.** A pod has a row of its own that opens and closes, with its containers under it: how many there are, the worst state among them, its ports and address, and whether one of them has a newer image. It works for pods from Quadlet files and pods made by hand. Ticking a pod ticks its containers; Stop, Kill, Restart, Pause and Update then name them and ask first while they are out of sight. A search or filter that finds a container inside opens its pod, and a pod is never split over two pages. The small extra container Podman makes for each pod is no longer listed. Needs Ghostship 0.0.7 on the host; until then the list is as before.
- **Podman hosts now say when a container is unhealthy, and alert about it (fix).** Podman leaves the health check out of the list Ghostship read, so an unhealthy container looked like any other running one there. The Containers list and the pods now show it, and Podman hosts send the same "unhealthy" alert as Docker hosts: one when it starts, and one when the container has been well for five minutes. A container that is only starting isn't unhealthy. After the update, a container that has been unhealthy for a while is told once.
- **A slow Podman is named in Ghostship's log (fix).** When Podman takes more than 3 seconds to list its containers, Bottleship can miss which pod they are in and which are unhealthy. The log now says so once, and again when it is over.
- **An unhealthy container's row is red (fix).** In the Containers list it had the page's own green behind it.
- **The Containers list on a phone takes two or three short lines for each container** instead of one for every column: its tick, name and state, then host, image and quick links. The rest is on the container's page.
- **Quadlets can be updated, started and stopped on Ubuntu (fix).** The files and commands Bottleship shows now take AppArmor's limit off Ghostship where it is given the system bus, so a new host needs no line added by hand. AppArmor then no longer limits Ghostship, which holds the container socket there already; [the guide](docs/GHOSTSHIP.md#apparmor-ubuntu-and-the-system-bus) says how to leave the line out.
- **Choose a file for an import from a host.** Beside each file box on Import, **Choose from a host** lists the files that import knows by name (compose files, a Caddyfile, `kuma.db` and others) in one folder you give Ghostship. It is off until someone allows it on the host itself, is read only, and ends by itself after 24 hours. A file with another name is still uploaded.
- **Room for more of what a newer Ghostship can do (fix).** A host tells Bottleship what its Ghostship can do; past 64 entries the rest were dropped without a word. Bottleship now reads 96, and newer entries are listed last so an older Bottleship still sees the ones it knows.
- **A new Ghostship file keeps AppArmor's limit off in either spelling (fix).** A host set up with Docker's older `apparmor:unconfined` lost it in the file Bottleship offered.
- **A container list that arrives early isn't lost (fix).** Two lists within a few seconds could leave a host's containers out of date for up to five minutes.
- **A slow host isn't said to have the Add form off (fix).** On a Podman host that writes stacks but doesn't make containers directly, a slow answer showed that the host doesn't allow it. The form now waits, and if the host stays silent it says that.
- **The new Ghostship file is more careful with what a host reports (fix).** A data folder or volume goes into it only when it is named for Ghostship, the page asks you to compare a folder with your own file, and lines to add back are yours to copy from your own file.
- **Dashboards have a fine mesh behind the widgets, on darker navy (Default theme, dark mode).** It
  replaces the weave and its patches of light. The widgets glow more softly, and the strip with the
  globe has no pattern. A dashboard's own picture still shows everywhere; light mode is unchanged.

## 0.0.6 (2026-12-25)

### Updating from 0.0.5

- Your data stays: it is updated by itself at the first start.
- **Then update Ghostship on every host: Bottleship first, Ghostship after.** Its own checks are
  stricter: see "Security: update Ghostship on every host" below. The versions and notes behind
  the update arrow and a host's Wi-Fi signal need it as well.
- **Security: if you edited or duplicated containers with Bottleship before, check their ports
  once.** Editing or duplicating a container now keeps the address each port is open on. Until a
  host's Ghostship is updated, Bottleship won't save a container there whose port names an
  address, or edit a stopped one on Docker; it says so.
- **On Podman hosts, replace Ghostship's file after that.** The host's page then says **Replace
  Ghostship's file on this host** and shows the new file with the commands: see "Security: on
  Podman hosts, update Ghostship, then replace its file" below. With the new file a host's other
  disks are named after their folder, so their charts start anew. A Docker host keeps working
  with the command it has; its page shows the new one too.
- **Bottleship comes with its Default theme only.** A site that used another theme shows Default.
  Your own themes and High contrast stay, and more themes are a download under Settings →
  Appearance.
- **Behind Traefik, copy the Traefik settings again** (Settings → Proxy), or add `Cookie` to
  `authResponseHeaders`, so that an app no longer sees its Bottleship pass.
- A stack from Git that holds any power over its host waits for an admin once after this update.
- A host that already allows `identify` asks many more ports once a day after its Ghostship is
  updated; take the word out of its `GHOSTSHIP_ALLOW` to stop that.

### What's new

- **Security: editing or duplicating a container keeps the address each port is open on.** The Ports box shows the address in front of a port that isn't open on every address (`127.0.0.1:8080:80`, `[::1]:8080:80`), and a stopped container on Docker shows the ports it is set to publish. If you edited or duplicated containers with Bottleship before, check their ports once. Needs the new Ghostship on the host: with an older one Bottleship says **Update Ghostship on this host first** where a port names an address or a Docker container is stopped, and changes nothing.
- **On Docker, Edit works for a container with a published port (fix).** It ended with "address already in use" and the old container was put back.
- **Dashboards have a background with texture and light (Default theme, dark mode).** A fine weave with soft patches of colour instead of black, and each widget glows in its own colour. **No glow around the widgets**, in a dashboard's own settings, turns the glow off for that dashboard. Visitors who aren't signed in see the glow but not the background; Default with its icons on one colour has neither.
- **A dashboard's own background picture shows in light mode (fix).** The Default theme's light side hid it.
- **The bell and its list are red on every page (Default).** They took the colour of the page they were opened on, so on a dashboard they were purple. Red is the colour of a dashboard's Alerts item too. Default with its icons on one colour keeps the bell it had.
- **Get more themes.** Settings, Appearance has a new tab of themes from bottleship.tech: look at one, get it, apply it, update it or remove it. Bottleship asks that site only when an admin uses the tab, and checks what it sends against a key built in. A signed list of your own works too, with `BOTTLESHIP_THEMES_URL` and `BOTTLESHIP_THEMES_KEY`. `bottleship theme-check <file>` says what is wrong with a theme package.
- **The setup command offers to show the machine's other disks.** It finds them and asks; if you say yes, Ghostship gets each one read-only, so you no longer write those lines by hand. With `--yes`, add `--disks`. Podman in your own account can't share a folder that has another disk mounted inside it, and the command now says which folder it leaves out. Host settings says it too, under the file it gives you.
- **A disk with something mounted inside no longer keeps Ghostship from starting (fix).** For Podman in your own account: the commands under the new file in Host settings look on the host for another disk or a network share mounted inside each disk, take that disk's line out and say why.
- **The Network map's traffic flow starts as a river.** **Flow style** still offers **Lanes** and **Comets**, and a style you picked before is kept.
- **Bottleship comes with its Default theme only.** The other themes are no longer part of the app. A site that used one shows Default, and nothing else about it changes. Your own themes, made with the Theme Template or added as a package, stay as they are, and so does High contrast.
- **Activity, Alerts is a timeline.** Alerts are on one line in the order they came, newest or oldest first. Those that came close together are one card that says what went first; a problem that has ended says how long it lasted, and one that is still there says so.
- **A job that checked in again is told for each problem that was told (fix).** A job that was late, came back and then failed within six hours had its failure told but not its second "checked in again", so the failure stayed open on the Alerts timeline. The same goes for Suricata running again. A job that keeps flipping still can't flood: at most one "checked in again" for each problem told.
- **The lists of sites in your Caddyfile show each app's name.** An app you added links to its page.
- **Your Caddyfile's sites: change their addresses.** Settings, Proxy, Edit your Caddyfile has a box for them, shown to you before anything is saved. A site with two addresses no longer shows them run together as one.
- **Proxy is green in Settings.** Cloudflare is orange and Security blue, so the list keeps a mix (Default theme).
- **Importing a Caddyfile shows every column (fix).** The "Who may open it" column could be cut off at the right edge: a long line explaining a row pushed it out. Those lines now wrap, and in a narrow window long addresses wrap too.
- **Your own account signed in from somewhere new: you are told.** Everyone, not only admins, in
  their bell, and by email when email is set up. Nobody else sees it.
- **Four alerts to switch on if you like them.** The internet at home was down (told when it is
  back), a device you chose went offline, someone asked for a film or show in Seerr, and a summary
  every Sunday morning.
- **Three more alerts.** A disk will be full within two weeks (on), new versions of your apps are
  waiting, and an app is answering much slower than usual (both off until you tick them).
- **Four new alerts.** A host has security updates waiting (once a week for each host), a host
  restarted, a new version of Bottleship is out, and a network cable or port slowed down. The first
  three are on: places that already hear of trouble on a host, or of a failed backup, hear them
  too. The last is off until you tick it.
- **Alerts: what is about Bottleship itself has its own group.** A new version, Bottleship not
  answering and the weekly summary are together, first in the list, in Settings, Alerts and when
  you make an access token. What you had ticked stays ticked.
- **Settings: what is worth a look is one box.** The notices are a line each, with the link to act on it and the whole story folded under it. Who is signed in and the version moved to one line under the title, so the settings start higher up.
- **Containers: Kill stands apart.** It is last, in red, away from Stop and Restart. A container that can't be ticked shows a lock that says why.
- **Sign-in has one leading button.** Jellyfin and Plex are under "More ways to sign in", the passkey button is the quieter one, and the top bar no longer repeats Sign in on that page.
- **Dashboards: an app tile too narrow for its name shows its picture, larger (Default).** The name stays for screen readers and when the pointer is on it. An item with nothing chosen links an admin to its settings.
- **Default: no empty side menu.** Someone with nothing in it gets the whole width.
- **The top links keep their names when they all fit (fix).** With fewer than four links, only the letters showed.
- **Network map: a device known only by its address shows the end of it,** so two such devices can be told apart. The fold buttons are easier to hit.
- **Each tab has its own name in the browser,** like "Images · Containers".
- **In Settings, Hosts, Containers and Network are now Host settings, Container settings and Network settings.** The menu's own pages keep their names. The buttons "Add a host" and "Add a user" are now "Add host" and "Add user".
- **The Graph item can draw your internet speed from UniFi.** Choose download, upload or both from a UniFi connection with a gateway. The graph starts empty and fills once a minute while an item shows it.
- **The Hosts item can compare hosts.** A new look, Compare, draws the processor, memory or fullest disk of every host over the last day on one chart.
- **The DNS blocking item has its buttons on it.** A two-factor admin sees Turn off and Turn on there; each first shows what it does, then asks Pi-hole.
- **The Containers list marks a newer image, and shows what is changing.** A blue arrow before the image's name says the host's update check found one. **Needs update** lists just those, and **Update all** opens a new screen with each image's version, release notes (asked from GitHub when you open it), data warning and a tick box for each container. Updating a container removes its arrow at once. Versions and notes need the newest Ghostship on the host.
- **On Docker, the Containers list keeps a container's image name.** Once a newer image had been downloaded under the same name, a container still on the old one showed a long code instead.
- **Security: update Ghostship on every host.** Five of Ghostship's own checks are stricter. What
  you may notice:
  - A new volume takes each option once, and any device that is a path counts as a folder of the
    host (inside the bind roots, unless the host allows `stack_powers`).
  - An image name in use on the host stays on its image: it can't be given to another image, and
    an upload that carries it doesn't take it. In use means a container was made from it, a stack
    or quadlet file names it, or a quadlet seen running on the host was made from it. To bring a
    new image under such a name, load it on the host, or allow `stack_write` and `stack_powers`
    there.
  - A volume of a protected container (Ghostship's own, Bottleship's, Caddy's) isn't given to
    another container, also while that container is stopped, removed or being made again:
    Ghostship remembers the volumes it has seen it with. Editing a container keeps the volumes it
    already has, and taking the protection off on the host frees them. Other apps' volumes can
    still be given to a new container; the label `ghostship.protected=true` on a container keeps
    its volumes its own (Bottleship then never touches that container either).
  - A folder a new container or a new volume mounts is walked from its bind root first, as a
    stack's folders already were: one reached through a symbolic link is refused. For this each
    bind root must be mounted into Ghostship's container at the same path, read-only; a bind root
    Ghostship can't see is refused too.
  - Hidden values are kept in an edited or duplicated container only if it has the same image, the
    same program and no new folder; otherwise write them out. **Save as image** now needs
    `console` on the host, since the image holds the container's files and hidden values. Hosts
    that allow `console` work as before.
- **Security: a stack from Git waits for you more often.** In a stack that holds any power
  over its host, only the image, the environment, the published ports, the command and the
  health check change on their own; any other change waits for an admin. Such a stack's next
  version waits once after this update.
- **Home network: a note about other apps on the same address.** The install guide says when to
  give Bottleship a name of its own. Ghostship's README says what a taken-over Bottleship can and
  can't do.
- **A container that shares the host's hostname or memory space can be updated (fix, #653).** Updating it, or making it again, failed and the old container was put back: the engine refused a hostname and a shared-memory size that were never set for it. Tried on Podman 5.4.2.
- **A refused "make the container" says why in Activity, and the host's own page shows the answer (fix, #654).** Activity said only "Refused", and the answer with the reason went to the host's Containers tab, which didn't show it.
- **The More menu of the top links stays on the screen (fix).** It opened past the right edge.
- **"Add a host" lands on its heading (fix).** The heading was under the top bars.
- **"1 day", "1 warning" (fix).** Hosts said "1 days 2 h" and Stacks "1 warnings".
- **Ghostship's help lists everything a host can allow**, with what only the host can give on its
  own, and `ghostship --help` no longer ends as a failure.
- **The Homarr import keeps a board's own see-through level for containers (fix).** Homarr 2.17 has one; it now comes across.
- **The Homarr import brings more apps (fix).** Items on a Homarr board that used Youtarr, Frigate, Prometheus, Dockhand, FreshRSS, ReCasaOS or PeaNUT were left behind with their connection; both now come across. Keys and passwords are still typed in again.
- **A theme package's background pictures work the same on the Plugins page as on the Theme Template tab (fix).** The dark side's own picture was left out without a word, so dark screens got the light side's. Pictures are now also drawn again there, without hidden details such as where they were taken, and dimmed as much as the words on them need: on a bright one the words at the foot of the page could not be read. A package may be 10 MB on both. One added before stays as it is; add it once more for the new way.
- **A theme package's own picture shows in the list of themes (fix).** `preview.png` was kept and never shown.
- **Security: on Podman hosts, update Ghostship, then replace its file.** The file Bottleship gave until now lets Ghostship reach more of a Podman host than it needs. The new one leaves that part out. The container socket is still in it, for the container list, also when you allow only readings; the page with the file now says which lines to leave out if you only want readings. In this order: first update Bottleship and Ghostship; the host's page then says **Replace Ghostship's file on this host** and shows the new file with the commands. An older Ghostship can't tell, so its host's page stays silent until you update it. Pairing, history and what you allow stay. Hosts with Docker keep what they have.
- **Docker hosts: Ghostship is given three files of the system disk, no longer the whole disk.** They are `/etc/machine-id`, `/etc/os-release` and `/etc/passwd`, read-only, as on Podman hosts: in the command Bottleship shows, in the setup command, and on hosts added through Portainer. A host shows the same disks and details as before. A Docker host you already have keeps working with its old command. Once its Ghostship is updated, its page says **Replace Ghostship's file on this host** and shows the new command, and how to list the lines of your other disks first.
- **The Docker command works on a host the setup command made (fix).** With the address `http://host.docker.internal:8585`, the command on the host's page now tells Docker what that name is. Without it Ghostship couldn't reach Bottleship.
- **A ZFS system disk shows its own size (fix).** With the three files, Ghostship could take the size of the disk its containers are on instead.
- **Other disks have a line each, with Podman as with Docker.** Only the system disk shows by itself. The new file already has a line for each disk a host showed until now; they are then named after their folder (`films`, not `/mnt/films`), so a disk's chart starts anew.
- **Drive health: the page has every step.** With Drive health ticked, the page that adds a host, and **Show the file to copy** on a host's page, now give the small timer that reads the drives, to copy with the rest. Before, they sent you to the guide.
- **Why a disk can be missing is said where you look for it.** Under a host's **Drives, Space**, and on the page that adds a host: with the line to add for each other disk.
- **The rate at the switch port on the Network map (#590).** With **Show internet traffic** on, a device that is alone on a port of a switch Ghostship reads over SNMP shows how much it is moving, counted at that port. Nothing new to allow: the same `snmp` word and the same switches in the host's `GHOSTSHIP_SNMP`; the host needs a Ghostship of this version. Read at most every ten seconds and only while the map is open; never kept. No rate where several devices share a port. Tried against a Linux bridge standing in for a switch, **not on a real switch**.
- **pfSense shows internet traffic on the Network map (#590).** With the REST API package, a pfSense firewall now gives the rate of its line to the internet (the interface named wan) and is drawn as the router (the interface named lan) with its name; its own ports no longer show as devices. The key needs to read two more things, see docs/NETWORK.md. Built from the package's own field names, **not tried against a real pfSense**.
- **MikroTik shows internet traffic on the Network map (#590).** With **Show internet traffic** on, a MikroTik router now gives the rate of its line to the internet (the interface in its list WAN), and it is on the map as the router (the interface in its list LAN) with its name, model and RouterOS version; devices with a lease are drawn under it. The same read-only user as before is enough. No rate for single devices. Tried against a real RouterOS 7.25.3 in a virtual machine, not on MikroTik hardware.
- **Two routers on the Network map (#590).** With more than one router, the internet line and its rate now come from the one that says its internet is up or counts its line (a firewall), not from whichever came first. An OpenWrt box that only passes its home network on is drawn as an access point, with its Wi-Fi devices under it.
- **OPNsense shows internet traffic on the Network map (#590).** With **Show internet traffic** on, an OPNsense firewall now gives the rate of its line to the internet (the interface named WAN in its setup), and it is on the map as the router, with its name and version (not when a device on the home network has a fixed ARP entry, which looks the same as the firewall's own). It gives no rate for single devices: OPNsense's own estimate read about half the real traffic when tried, so it is left out. The key needs one more right, **Reporting: Traffic**, which only reads: see "OPNsense and pfSense: a read-only user" in docs/NETWORK.md. Without it the map stays as it was. Tried against a real OPNsense 26.7 in a virtual machine.
- **OpenWrt shows traffic on the Network map (#590).** With **Show internet traffic** on, an OpenWrt router now gives the internet line's rate and the rate of each device on its own Wi-Fi; before, only UniFi did. The router itself is on the map with its name, model and OpenWrt version, and Wi-Fi devices show their signal and network. A device on a cable has no rate: OpenWrt doesn't count those one by one. The read-only user needs a few more rights: see "OpenWrt: a read-only user" in docs/NETWORK.md. With the old rights the map stays as it was.
- **Host watch sees new ports on Podman hosts (fix).** Ghostship took itself to be on a network of its
  own there, even with the host's, so it never reported the host's listening ports.
- **What only looks is turned on with the host's own code (#628).** Finding devices, the daily port
  check, asking which app answers, the switch port, switches over SNMP, intrusion alerts, host watch,
  virtual machines, system logs, and reading disks, network settings and accounts can be switched on and
  off without a new file each time. Tick them under **What this host allows** and give that host's own
  Ghostship code. A passkey can't turn them on or off. The ten powerful ones are still set on the
  host only. **New hosts are ready from the start** for system logs and Suricata's alerts, and with
  Docker and root Podman for disks, network settings and accounts: all switched off until you turn
  them on. The page says so before you copy the file, and which lines to delete to leave one out. The
  others need the new file once, when you tick them: finding devices, the daily port check, which app
  answers and host watch, because they need the host's own network; the switch port and virtual
  machines; and disks, network settings and accounts with Podman in your own account and on Podman
  hosts added through Portainer. Hosts you already have need the new Ghostship and the new file from
  their page. Docker hosts need one command more for disks, network settings and accounts (an account
  the system bus knows); the page
  shows it.
- **Page access shows its whole table again (fix).** On a wide screen, **Settings, Users, Page access** squeezed the table into half the page and cut off who can open each thing.
- A Matrix server (Synapse) that leaves sign-in to Matrix Authentication Service no longer fails an
  invite's account with only an error number (403): Bottleship says why, and says so already when
  you save an invite with Matrix ticked.
- **Add a tile is shorter (#644).** On the older dashboard editor only the chosen kind's boxes show,
  and an app widget can pick an app already connected under **Settings, Apps** instead of typing its
  address again.
- **Sign-in lines for Matrix and Mastodon (#525, #526).** Under **Settings, Apps**, **Change** on a
  Synapse, Tuwunel or Mastodon app shows the lines to paste so people sign in there with your login
  service, the redirect address to give it, and what to watch out for. Bottleship changes nothing on
  those servers and never asks for the secret.
- **Settings pages are easier to read in the dark (Default).** The page's title and introduction keep to a column on the left, where the globe behind has faded out, so no small words sit on its lines.
- **Default's last old-design controls are gone (fix).** Choosing one of a few is now outlined buttons with the chosen one tinted, in every form, not big round circles (a list with explanations keeps small dots). Tree/Rings, the other segmented choices, the "i" buttons and colour swatches have small corners. Dashboards pages use their icon's own violet, "good" is green on the light side too, the focus ring takes the page's colour, and the old indigo left in links, buttons and charts is gone.
- **Keep the Traefik you already have.** On **Settings, Proxy**, choose Traefik 3 instead of Caddy. Bottleship writes one settings file of its own, asks Traefik whether it took it, and puts the old one back if not; your labels and files stay as they are. It refuses while one of your routers would let people past the sign-in, looks again every minute and alerts you, and "Stop using Traefik" first lists what would become open. Needs Traefik's settings folder (`BOTTLESHIP_TRAEFIK_DIR`) and its API: see docs/TRAEFIK.md. Caddy stays the default and works as before.
- **The Network map's traffic flow can be drawn as comets or as a river (#627).** Under **Show internet traffic** and **Motion**, **Flow style** offers **Lanes** (as before), **Comets** (lights with tails running along fine wires) and **River** (curved branches filled with drifting grains; in rings and large stacked maps it keeps to the straight course). Thicker or bigger is more, faster is busier. With motion off or your device's less-motion setting, comet tails and arrowheads still show which way. The choice is kept in your browser.
- **A new host with Podman 4.9 (Ubuntu 24.04) pairs at the first try (fix).** Podman gave Ghostship its new data folder only at the second start, so the keys couldn't be saved until you restarted it. Ghostship now stops by itself then, its service starts it again, and the same code pairs it.
- **The setup command connects the Traefik you have.** `sh setup.sh` now finds a Traefik 3 in a container, gives Bottleship its settings folder and network, and connects the two. It shows every change first, asks once, and can undo it; undo lists the apps that would become open. If Traefik lacks a start setting, it adds that in a file of its own and restarts Traefik once, after saying so; if your sites don't come back as they were, it puts Traefik back. New commands: `bottleship traefik-connect` and `traefik-disconnect`.
- **Go online with Cloudflare on one page (#632).** Under **Settings, Cloudflare**, six steps in order: the address, the tunnel, the token, starting `cloudflared`, telling visitors apart and going online. A step is ticked only when Bottleship has seen it work, by opening your address from outside through Cloudflare, and loses its tick when it stops working. Cloudflare's token form opens with the DNS permission filled in, the token is tried before it is kept, and one paste starts the tunnel with Podman or Docker. Behind the tunnel Caddy now makes its own certificate, which it could not get before; **Off** and **Direct** give it public ones again. The pages it brings together still work as they did. Not tried with a real Cloudflare account yet.
- **An alert when the Cloudflare tunnel changes address.** When `cloudflared` gets another address than the one Caddy trusts, everyone shares one address again. Bottleship now notices within a few minutes of a visit, checks it with one look from outside, and says once what to press.
- **The Proxy page refuses an address others at home share, too (security).** Its Cloudflare tunnel box took Caddy's own address or a container network's gateway, which let anyone at home pretend to come from anywhere. One saved before keeps working, and the page says what to do.
- **A dashboard's own background picture shows in the Default theme (fix).** The theme's page background covered it. With "more contrast" on, Default still leaves the picture out.
- **Cards over a background picture are at least 75% solid (was 60).** At 60, words were too faint over some pictures in more than half of the colour sets. Dashboards without a picture don't change.
- **"Host offline" has room of its own at every alert place.** A place gets at most 20 alerts an hour; 5 more are now kept for a host going offline or a failing drive, besides the 10 for sign-in and Co-Admin alerts. The note about held-back alerts no longer says room is kept for intrusion alerts: it never was.
- **A dashboard's containers have their own see-through level.** In a dashboard's settings, "How solid the containers are" sets them apart from the cards inside. Empty leaves every dashboard as it was: containers are clear, or like the cards when those are below 100. Over a background picture it is at least 75%, so their names stay readable.
- **Default's light side is new.** Black words and black icons, with the colour in the backgrounds: the menu and the top are a solid band of the colour of the part you are in (violet on Dashboards, orange on Hosts, red on Status and so on), cards are white with a filled title bar, and each app's tile is its own colour. It replaces the mid grey. App pictures keep their own colours; the dark side, high contrast and icons on one colour are unchanged.
- **Frigate as a connected app.** A new **Cameras** item shows which cameras are online and what they saw last, as a list or as cards with pictures. It starts admins only; pictures pass through Bottleship, are kept in memory only, and never show a camera's address. Edit the connection to tick zones: an alert then says what was seen, in which zone, by which camera (at most one every 5 minutes for a zone, 10 an hour in all, without a picture). It uses Frigate's own web address and sign-in: no MQTT and no live video.
- **The Video item has its icon in the add panel (fix).**
- **Quiet hours.** On **Settings, Alerts**, choose days and a time in which nothing is sent to your phone, email or chat: drag the night on a line, or type the times. The bell and **Activity, Alerts** keep every alert and mark the ones held back. A host going offline or a failing drive can still be sent. When they end, one message says how many alerts were held back and what is still wrong.
- **Your own alerts on a dashboard.** An Alerts item can show **My alerts, as in the bell**: refresh it, pick several and delete them, and have it play a sound for new ones (off unless you switch it on). In the Default theme, Refresh and the bell's small buttons look like the other buttons.
- **One "Select all" on the import lists (fix).** "Tick all" and "Untick all" beside it did the same; they now show only without JavaScript. An address that looks like a site's own main address is still left out unless you tick it by itself, and the icons' box says what it is for.
- **Import your apps from Traefik.** Under **Settings → Server → Import**, give the address of Traefik's dashboard, and Bottleship lists every web address Traefik serves, from container labels and settings files alike. Tick the ones to add. It only reads: nothing in Traefik changes, and passwords in its settings are never shown or kept.
- **Backups on another disk: the finished lines are on the Backups page (#634).** While backups are on the same disk as the data, the page shows the folder command, the lines to add and the restart command for how Bottleship runs there (your own Podman, root Podman or Docker), for the folder you type.
- **Add a host: three ready-made choices (#629).** "Only look" (the start), "Look after my containers" (also start, stop, restart, update and logs) and "Choose myself". The boxes stay in view and show what each choice ticks.
- **Which code is wanted: the host's or Bottleship's (#622).** Every field names its code. A host's page says before the ticks whether that host's own code is set up, with the command that does it for root Podman, your own account's Podman and Docker (needs the new Ghostship), and why it is a separate code. A new page, **The two codes**, explains both, the 15 minutes, `ghostship unlock` and passkeys. When a code is asked for has not changed.
- **Ghostship can't open the container socket: the page says how old that is, and links the whole corrected file (#623).** It says when the problem was found and since when this Ghostship has been running, that a changed file isn't in use until a restart, and when `systemctl daemon-reload` is missing, but only what Ghostship can really tell (needs the new Ghostship). When the host isn't connected, it says the message may be out of date. **Show the whole corrected file** opens the finished file for that host.
- **Add several hosts at once through Portainer.** Under **Settings → Hosts → Several, through Portainer**, give Portainer's address and an access token, tick hosts, and Portainer starts Ghostship on each; nothing to type on any host. Docker and root Podman. The token is only held in memory and forgotten when it is done. What fails is taken away again, with the reason. Each host added this way gives Ghostship the container socket, whatever you choose there; the page says so, and what to do for a host that should only give readings. Not tried with Portainer's edge agents.
- **"Add passkey" says to choose your own password first (fix).** A new account was told its passkey didn't work, and so was anyone whose request the server could not answer.
- **The host graphs under Status open quickly over 7 days (fix).** They took seconds, because every host's whole history was read to draw three numbers.
- **A live log opens at its newest line in Safari (fix).**
- **The month calendar on a dashboard marks the same day the clock shows (fix).** It marked the server's day, which could be a day off from yours.
- **A new dashboard never takes a deleted one's number (fix).** A saved link to a deleted dashboard could open the new one.
- **Small Safari and screen reader fixes.** Closing search puts you back on the search button; the Status page is only linked while there is one; the host's network name box and the counted link's name box have names a screen reader can read.
- **Permissions only the host can set: tick them and copy the finished file (#624).** On a host's page, the boxes under "Set on the host only" can be ticked now, and **Show the file to copy** gives Ghostship's whole file for root Podman, your own account's Podman or Docker: every mount, setting and group each one needs, what the host must have first, and the commands. Extra host steps show only for the five that need them. Bottleship still changes nothing itself. "Add a host" writes the same finished file.
- **Which switch port a host is plugged into works in a container (`lldp`).** Ghostship's image now has the tool that asks the host's lldpd.
- **A save no longer fails with "database is locked" when something else writes at the same moment (fix) (#640).** A command run on the server, such as a password reset, could make a page's save or a background check fail at once. It now waits its turn.
- **Bottleship asks for your password again less often (#636).** Everyday actions no longer ask: starting, stopping, restarting and updating containers, services and pods, waking a device, checking for updates, update windows, alert limits and drive names. Neither does the safer side of a switch, such as taking Bottleship offline, Cloudflare off or stricter sign-in limits. For the rest, the 10 minutes now run from your last admin action, up to an hour after the password. Two-factor sign-in is still needed, and going online, plugins, tokens and backup downloads still ask for a fresh code every time.
- **Changing what a host allows, or its disks, network and accounts, asks only for the host's own code (#637).** Bottleship's password is no longer asked as well. While a host is still unlocked and no code is typed, the password is asked.
- **Muting an intrusion alert, and the lowest level shown, need two-factor (security, #638).** An admin sign-in alone was enough.
- **Setting up two-factor brings you back to the page that asked for it (#631).** The messages no longer say to sign in again: the sign-in you already have counts from the moment two-factor is on. If you only have a passkey, sign in with it instead.
- **Hosts, Apps, Cloudflare, Alerts and Access tokens say at the top when a change needs two-factor (#630).** Their forms are then greyed out, where you used to find out only after filling one in.
- **The Add an app form is shorter (#633).** "Account domain" shows only for apps that use it (Synapse and Stalwart), and the address people use and the app's own certificate are under "More options".
- **"Keep the activity log" has its choices under it (#635, fix).** Beside it they squeezed its words into a narrow column.
- **Bring your setup over from Beszel.** On **Settings, Import**, choose Beszel: from a host's Ghostship in one press, or from its `data.db`. Its hosts' alert limits, network monitors and alert addresses are shown first, and you leave out what you don't want. Limits for a host that isn't in Bottleship yet wait until you add it. Past readings aren't brought over.
- **The Import page is one list.** Choose the app under **Import from**, and the page shows only what that app needs, with the hosts it was found on.
- **The Status page no longer gets slower the longer it is open (#611, fix).** Each minute's refresh started another drawing of every heartbeat on top of the last. And with more than 20 checks the heartbeats in the list now stand still; a check you open moves. A shorter list is much lighter to draw too: without a graphics card, 20 moving heartbeats went from 25 to 55 frames a second, looking the same.
- **Dragging the network map no longer selects text in Safari (fix).**
- **"Open" on a stack found only by its containers no longer says "Page not found" (fix).** It shows the containers and their logs, and why there is no file to show or change.
- **Each part of a Settings page is a card again (#607).** A border, more space between parts and a larger heading show which help and button belong together.
- **The setup command accepts Bottleship's data in `/opt/bottleship` (fix, #625).** A folder there that Bottleship's own container mounts stays as it is, where the command used to stop. After a Caddy connection made by hand it says what may be left to do, not that everything is set up.
- **Layout and Light mode faults found in Safari (fix).** Editing a connected app no longer scrolls sideways; the "Any app" list in Add widget is full height; status cards line up and the count says "paused"; on a light page the globe and the log colours read clearly; narrow windows no longer scroll sideways on Logs, Containers and Appearance.
- **The links along the top fit again when the menu opens (fix).** Opening the menu could push the last links and "More" off the screen, and the whole page scrolled sideways.
- **Select all for lists of tick boxes.** Groups, tags, days, what a host may do and every other list of two or more tick boxes now has a "Select all" above it.
- **Settings pages take their own icon's colour.** In the Default theme every Settings page was teal. Each now has the colour of its icon in the Settings list: Proxy orange, App access green, and so on. Inbox and Invites, which had no icon colour, are sky blue and pink.
- **A ring layout for the network map (#591).** Under **Network → Map**, **Tree / Rings** puts the router in the middle with everything in rings around it; your choice is saved to your account. A network too wide to read as a tree is now stacked in columns. Large maps animate much faster, and you can drag the map from a device as well as from empty space (fix).
- **Activity has an Alerts tab (#619).** Every alert with its whole message, newest first, a page at a time, with Mark read and Delete. The bell keeps its short lines and links there, and an admin's saved `/alerts` address opens it. In the bell, the "your access ends" notice now wraps so members can read it.
- **Find on the network map (#594).** A box above the map's options (or press `/`) searches names, addresses, makers, services and ports, says what matched, and moves the map to each result. A device's details now list what it is connected to, with a Back button in the map's side panel.
- **Ghostship works with root Podman as it is installed.** The file under **Settings → Hosts** is now all there is to it: no user to make, no change to Podman's socket, no rule. Ghostship runs as root there with every capability dropped, as only root may open that socket. The separate user and its steps show only if you tick something Ghostship can't do as root (service control, writing stacks, or changing disks, network or accounts). The setup command does the same. Hosts already set up keep working as they are.
- **A socket only root may open no longer says "put that account in the group root" (fix).** The host's page now gives the right change, and says that `docker.sock` can be Podman's socket under Docker's usual name.
- **Draw anything your Prometheus or Grafana keeps.** Connect either under **Settings → Apps**; **Status → Graphs** then has **+ New graph**: type a query, or pick a name or a Grafana panel, choose the time and what the numbers are, and see up to 12 lines with their current, average, lowest and highest values. Save it, and put it on a dashboard as a **Graph** item (for admins only until you change that). Bottleship only reads: the data stays in Prometheus and Grafana.
- **A ReCasaOS tile (#589).** Processor, memory, network and free space, read with ReCasaOS's Read only token.
- **Share the network map with a link.** Under **Network → Map → Share this map**, make a read-only link for someone without an account, such as an installer. It works for 1, 7 or 30 days, can have a password, and can be removed at any time. You choose whether it shows device names and who is online; it never shows addresses, notes, makers, open ports or traffic.
- **The network map as it was at any past time.** Above the map, pick a date and time to see who was offline, how busy each link was and what each device was connected through, without the devices that weren't here yet. A line above the map says what differed from now. Save a moment with a name to go back to it. It needs network history (**Settings → Network**), and connections are recorded from this version on.
- **One passkey approves permission changes on every host (#610).** The host gets only the public half, on its own side, and checks each approval itself. Codes keep working. Needs the new Ghostship.
- **Choose what a new host may do (#610).** Tick it under "Add a host" and the start command already has it. "Pair again" keeps what the host allows now.
- **TP-Link Omada on the network map (#590).** A new app connection reads an Omada controller's switches, access points and clients through its Open API. It only reads, and follows the first site. Not yet tried with real Omada hardware.
- **Speedtest Tracker shows its history (#588).** Under the latest result: the last 24 hours and 7 days (average, best and worst), and a small graph of the download.
- **A host's Wi-Fi signal.** A host joined to Wi-Fi shows the signal beside that card's speeds. It needs Ghostship 0.0.6 on the host's network; an older one shows nothing new.
- **Containers: sorting by State puts what needs a look first (fix).** It sorted by running or stopped only, so an unhealthy container was lost among the running ones. Dead and unhealthy containers now come first, each together, then those starting or failed, paused, stopped, and last the ones that are fine.
- **System logs on a host's page.** A new **System** tab reads the host's own system logs (systemd's journal) from Bottleship: search, warnings or errors only, one service, live, and a download, with a chart of when they were written. It is off until the host's own `GHOSTSHIP_ALLOW` has `system_logs`; it needs two-factor sign-in and nothing is kept. `docs/GHOSTSHIP.md` says what to mount.
- **A host's disks, network settings and accounts.** Three more parts of the **System** tab list what the host's own services say: each disk, what is on it and where it is mounted; each network card with its addresses, router and name servers; and the people with an account. Each is off until the host's own `GHOSTSHIP_ALLOW` has `disks_read`, `network_read` or `accounts_read`. `docs/GHOSTSHIP.md` says what the host needs.
- **Change a host's disks, network settings and accounts.** On the **System** tab you can mount, unmount and format disks the system doesn't use; change a card's address, router and name servers; and add, change, lock and remove accounts. New network settings are on trial: the host goes back by itself after a minute unless you press **Keep them**. Every change needs a new code from the host's authenticator and is in the activity log. It is off until the host's own `GHOSTSHIP_ALLOW` has `disks_change`, `network_change` or `accounts_change`, and needs a polkit rule you write on the host; `docs/GHOSTSHIP.md` has it.
- **A host that reconnects no longer leaves a page waiting (fix).** What was asked over the lost connection ends at once instead of after its full waiting time.
- **"How this works" is now a small "i" beside the heading (#606).** It opens with a click, a tap or the keyboard, and closes with Esc.
- **The ThingPort tile keeps showing the newest models (fix).** Each left the tile an hour after it was added.
- **A new widget tile uses the connected app you picked (fix, #651).** With two connected apps of the same kind at the same address, the tile was tied to the first one, whichever was picked. A picked app that is gone, or is another app or address, is refused.
- **A stopped Mastodon is called that when a notice can't be posted (fix, #525).** With the server stopped behind its proxy, the page said Mastodon wouldn't take the post; it now says the server didn't answer. Found by trying it against a real Mastodon.
- **The Mastodon sign-in lines also show on a Mastodon (with admin reads) app (fix, #525).** **Change** showed them only on a plain **Mastodon** app.
- **A Mastodon post for a notice made after deleting another is no longer lost (fix, #525).** Made within an hour, Mastodon could answer with the deleted notice's post and not make a new one.
- **Bring your Homelable map to Network.** On **Settings, Import**, choose Homelable's database or its YAML export, or let a host's Ghostship fetch the database. Device names, types, places on **My diagram** and line labels, notes and links you drew are shown first, and only what you haven't set yourself is filled.
- **Tags on network devices.** Give a device as many tags as you like on its page, in the theme's colours; the **Clients** list shows them and can be narrowed to one. Only admins see them.
- **Notes and your own links on Network.** A device's page has a **Notes** box (up to 1,000 characters), and the **Hardware Map** panel can draw dotted links between two devices with a short label, for wiring the network can't report. Only admins see them; forgetting a device removes them, and they are in backups.
- **Card decks on a dashboard (#583).** A container can hold several cards and show one at a time: switch by name, arrows or keys, or let them rotate (off until you turn it on; it waits while you use the deck and stays off if your device asks for less motion). Turn it on in the container's settings while editing. A Homarr import keeps a deck as a deck.
- **Many more apps are recognised on the network: 316, up from 8.** A host whose own `GHOSTSHIP_ALLOW` has `identify` now also asks the web ports of well-known apps (Home Assistant, Portainer, Proxmox VE, Pi-hole, Grafana, Uptime Kuma, qBittorrent, Nextcloud, printers and more) a few fixed questions once a day, on 150 fixed ports, some of them over https. Databases, file servers, DNS and other services that aren't the web are asked for their version or abilities in their own protocol, never with a sign-in. The device's page and the maps show the app's name in place of "web (8080)", marked **Recognised**, with **Add it as an app** for the ones Bottleship can connect. Only the app's name from Ghostship's own list is sent, never the answer. **If you already allow `identify`, updating Ghostship makes it ask these ports too;** take the word away to stop it. See `docs/NETWORK.md`.
- **FreshRSS is an app Bottleship can read.** Add **FreshRSS** under Settings → Apps with your user name and its API password, written `username:password`; Bottleship asks FreshRSS for its own key each time it looks, so nothing has to be fetched by hand. Its tile shows unread articles, how many feeds have something new, how many feeds there are, and the five newest unread articles; it only reads and never marks anything read. Found apps recognise the `freshrss/freshrss` and `linuxserver/freshrss` images, and a new tile starts admins-only. Its requests were tried by hand against a real FreshRSS 1.31.0 (sign-in, counts, newest articles, a wrong password, the uptime check) and the tests read answers recorded from it; the tile itself has not yet been seen in a build. The `form` sign-in learns to keep a token from a text answer (built-in files only).
- **OPNsense's DHCP leases reach the network map (#590).** The OPNsense connection now reads the leases of Kea and of Dnsmasq as well as the ARP table, so devices that are off show too, with the name and maker OPNsense knows. A key without those rights keeps working as before. **NETWORK.md** says which rights to give, including "Deny config write". Tried against a real OPNsense 26.7 in a virtual machine.
- **The menu unfolds again when links are shown along the top (fix).** In the Default theme the fold button did nothing you could see: the menu stayed icons only. Unfolded, it shows the names again.
- **No red square around Status in the menu.** In the Default theme, while a check is down, a thin square pulsed around the icon. The red heartbeat and the number stay.
- **Network has an Analytics tab.** Traffic over the last 24 hours, 7 days or 30 days: over time by device, the biggest devices and apps, and the busiest hours of the week. Pick a device to see only that one. It adds up what Bottleship already kept, so it starts with your network history, and the numbers are estimates from a reading every five minutes.
- **Behind Traefik, an app no longer sees its Bottleship pass.** Caddy and nginx already kept it back. Copy the Traefik settings again under **Settings → Proxy**, or add `Cookie` to `authResponseHeaders`.

### Known limits

- Images are for x86 only, so a Raspberry Pi can't use them.
- An update can't be undone without a backup: 0.0.5 can't open the data once 0.0.6 has started.
- People sharing one address are stopped together after five wrong tries. Behind a Cloudflare
  tunnel, turn on real visitor addresses (Settings → Proxy), or this covers every visitor.
- "Home network only" has been tried from one phone network, direct and through a Cloudflare
  tunnel. Other networks and proxies have not been tried.
- Touch dragging on a real phone and a real screen reader have not been tried.
- Not tried on the real thing yet: pfSense's traffic on the Network map, the rate at a switch
  port (tried against a Linux bridge), TP-Link Omada hardware, MikroTik hardware (RouterOS was
  tried in a virtual machine, as was OPNsense), going online with a real Cloudflare account, and
  Portainer's edge agents.
- The update arrow follows the host's own update check. An image built on the host itself gets
  none, and where the image's registry can't be asked, an arrow can be missing after containers
  were updated outside Bottleship.
- On Docker, a container made from an image's full name (seen with
  `docker.io/library/nginx:alpine`) gets no update arrow, while one made from `nginx:alpine` does.
  No arrow on such a container doesn't mean it is up to date.
- Updating a theme you downloaded changes every site that uses it at once; getting one changes
  nothing until you apply it.
- A port without a fixed number on the host, or with a range: for a stopped Docker container the
  Edit form writes it with `0`, says so, and won't save until you give it a number or take the
  line out. On a running container, the number it has now is saved as fixed.
- Update Bottleship before Ghostship. Where a host's Ghostship is updated first: on a container
  with a port on one address, the older Bottleship can't change or add a port, in Edit or in
  Duplicate, or save one whose port has no fixed number on the host, even unchanged. Nothing
  changes then, and the activity log says why (**update Bottleship first**). A Duplicate that
  ends as a `.container` file isn't caught: check the port's address in the file before you save
  it.
- On a Docker host without IPv6, a port open on every address shows with `0.0.0.0` in front. With
  an older Ghostship on that host it can't be saved until Ghostship is updated.
- Podman lists a port published on `0.0.0.0` on purpose the same as one on every address, so the
  form shows no address for it, and saving can add IPv6 to that port.
- In Default's dark mode, coloured titles on see-through cards are hard to read over a light
  background picture.

## 0.0.5 (2026-12-21)

### Updating from 0.0.4

- Make a backup first (Settings → Backups). Your data is updated by itself at the first start.
- **Press Send to Caddy again after updating** (Settings → Proxy). It closes a hole for Caddyfile
  sites that use Bottleship's sign-in and have `handle`, `handle_path` or `route` blocks: see "Security: Bottleship's sign-in now
  covers `handle` and `route` blocks too" below. Until you press it, nothing changes.
- **Update Ghostship on every host too.** Each container's disk speed, the new Logs screen and
  importing from your server need it, and it fixes container updates on Podman that failed over
  memory swappiness.
- The Paper and Plain themes and Tracearr support are gone; a saved Tracearr connection and its key
  are deleted at the update.

### What's new

- **The menu's glow stays on the current item's icon (fix).** In the Default theme, with the menu open and its names showing, the glow sat out to the right of the name.
- **The device names found in a Scanopy file are shown full width (fix).** On a wide screen the table was squeezed into a narrow box beside its button, which it could cover.
- **A Graph item's settings say that host readings only show while the item is for admins only (#585).** Opened to others, they were left out without a word.
- **The status page no longer says "Everything is up." when nothing on it has an answer (fix).** With only checks that show "?", it says neither up nor down.
- **Putting a just connected app on a dashboard ticks only that one (fix).** With several of the same app, all of them were ticked.
- **An invite that makes a Matrix account says how to sign in to it.** With the username and the new password Bottleship shows, not a single sign-on button, which would make a second Matrix account (#526).
- **A check without an answer yet shows "?" instead of "Not checked yet".** On Status, dashboard tiles and their key, the Uptime widget, the status page and pages' status marks. The words are its hover text, and screen readers still say them.
- **MikroTik leases count from when the router last heard the device (fix).** A device that had left still counted as seen while its lease lasted. Its last seen now follows the lease's own time, so it shows as away and the "not seen for N days" alert comes.
- **A DHCP lease no longer counts as seeing a device (fix).** With pfSense or Pi-hole connected, a device that had left still showed as seen while its lease lasted, so the "not seen for N days" alert came late or never. A lease now adds the name and address only; what sees the device (the ARP table, Pi-hole's device table, another source) moves its last seen. A new device that only a lease names is still added and alerted. Pi-hole's device table also lists devices that have left and is not changed by this.
- **The bell: delete several alerts at once, and a sound for new ones (#587).** **Select** puts a box beside each alert on the bell's page; **Delete** asks first. **Play a sound for new alerts**, at the foot of the bell, is each person's own choice and off until they turn it on. While it is on, an open page looks for new alerts every 30 seconds and plays one sound however many arrived; a browser plays nothing on a page nobody has clicked or typed on yet.
- **Speeds stay on one line (fix).** On a container's page and beside every speed chart, a narrow space could break "MB/s" after its slash.
- **After connecting an app, Bottleship says it isn't on a dashboard yet and takes you there (#597).** The message after **Add app** now has a dashboard to choose and **Show it on this dashboard**, which opens that dashboard's editor with the app already chosen in its add panel. The panel is titled **Add an item to this dashboard** and says that it picks from the apps you connected and doesn't add them again. **App news** can now show an app from a plugin, or one you made yourself: before, only the apps built into Bottleship could be chosen, and a plugin's needed its address typed a second time under **Edit tiles**. An item that shows one starts admins-only.
- **A plugin file with a modifier this version doesn't know names it (#598, #599).** The refusal quoted the whole template, so a file with two modifiers left its author guessing which was unknown; it now says `an unknown modifier, decimal (this version knows 02, count, …)`, and a known modifier used without its value, or with one it doesn't take, says that. `docs/INTEGRATIONS.md` gives the first release of each modifier: all from 0.0.1, except `decimal` from 0.0.4 (so a file using it is refused by 0.0.3). The file is still refused at **Check the plugin**, before anything is installed.
- **The database check forms say how to change a password, and which port is used (fix).** The add form still said to remove the check and add it again to change its password; it now points to **Change the account or password** on the check's own page. Its port hint gives each database's usual port instead of the TCP and DNS words, and a refused second check of the same database says that the account does not make it a new one.
- **Disk speed for each container.** Ghostship now sends each running container's disk speed (bytes read and written a second, from the engine's block counts) with its processor, memory and network every 15 seconds, and Bottleship keeps it by the minute, hour and day like the network. It shows as a **Disk speed** column in the Containers table (off at first, under Columns), a fourth figure with its trend on a container's page, a **Disk** chart on its Stats tab, a **Container disk** chart on a host's Disk tab, a **Disk speed** column on the Logs overview and a line in a single log pane, and **Disk speed** in the busiest containers. An older Ghostship shows a dash or nothing, never 0, and so does Podman when it gives no block counts: rootless Podman without the I/O controller delegated never does, and on Podman a container that has not used its disk yet says nothing until it does. Migration 0226 adds the sums; update Ghostship on the hosts to get it.
- **A container's Status card no longer breaks its dates and ID mid-word, and panels that scroll by themselves get a scroll bar in the theme's colours (fix).** At 1440px the card's second column was squeezed, so "Started" read "2026-11-2 / 0 08:54" and the ID was cut in two; the two columns are even again. The Settings menu column and the Logs panes had a bright white scroll bar in Firefox, dark modes included; it now follows the theme's text colour, and High contrast keeps the system's bars.
- **Status: badges for a check.** A check's own page can give it a badge: a small picture for a README, a wiki or a forum that says up or down, the uptime or response time over 1, 7, 30 or 90 days, or the days its certificate has left, with your words on the left in one of three shapes. The page shows it while you choose and gives the address, a Markdown line and an HTML line to copy. Anyone with the address can see the picture without signing in; it holds only what you chose, never the check's address, and nothing added to the address changes it. "Make a new address" stops the old one at once.
- **The Speedtest Tracker tile reads current Speedtest Tracker again (fix).** Speedtest Tracker 1.15 names its readable speeds `download_bits_human` and `upload_bits_human`; the tile read only the older `…_humanized` names, so against a current Speedtest Tracker it showed "Unreadable". It reads both now. Found by running a real Speedtest Tracker 1.15.3 for #588; the tile read its real answer afterwards, and the test reads that answer.
- **Youtarr is an app Bottleship can read (#589).** Add **Youtarr** under Settings → Apps with a **status key** (Youtarr's Settings → API keys, role `status_read`): it can read Youtarr's status summary and nothing else, and was refused on everything else when tried. The tile shows channels followed, videos on disk, the space they use, whether downloads are paused by Youtarr's storage limit, downloads in progress, the last run (downloaded and failed) and the three newest downloads. Found apps recognise the `dialmaster/youtarr` image, and a new tile starts admins-only. Tried by hand against Youtarr 1.97.2 (its database filled by hand, because YouTube refused this machine, so no download was real); the tests read the recorded answer, and the tile itself has not yet been seen in a build.
- **Dockhand is an app Bottleship can read (#589).** Add **Dockhand** under Settings → Apps with an empty key and its address. Its tile shows containers running and not running, stacks, containers with an update waiting, and the Dockhand environments that are not answering. It reads Dockhand's metrics page (turn it on with `EXPORT_METRICS=true`, plus `EXPORT_METRICS_PUBLIC=true` when Dockhand's sign-in is on), because Dockhand's API tokens carry every right of their user and Bottleship does not keep a key like that; the guide says what the page shows and that its port must stay private. Found apps recognise the `fnsys/dockhand` image, and a new tile starts admins-only. Tried by hand against Dockhand 1.0.62 (containers in every state, a stack, an environment that does not answer); the tests read an answer recorded from it, and the tile itself has not yet been seen in a build.
- **A Graph item for boards (#585).** Choose up to four readings from your hosts (CPU, memory, network, disk speed, load, temperature) and from Pi-hole (queries and blocked, last 24 hours), qBittorrent (download and upload speed) and Jellyfin (streams playing), one graph each or together (readings share a graph only when they are in the same unit). The item shows the last hour, 12 hours or 24 hours, with buttons on the tile, and pointing at a graph says the time and the values. They are the same graphs as on a host's page. A new Graph item is for admins only; if you open it to others, they see its app readings and never its hosts. An app reading is kept one a minute for 24 hours, only while a graph shows it, so its graph starts empty. The Homarr import turns a metric graph into this item when everything it draws is one of those app readings; any other metric graph stays an App news item.
- **Settings → Pages → Subdomains: tick several entries, then delete them or move them to another site.** Each app row has a tick box, with a bar of **Delete…** and, when there is another site, a site choice and **Move to site**; **Tick all shown** is a link, and the search (by name or address) and the Name / Address sort are plain links and a form the server answers, so none of it needs a script. Delete and Move first ask: they name the ticked entries and say what happens (an address behind Bottleship's sign-in is shut right away, then Send takes it out of Caddy, an app in your own Caddyfile also needs its gate line removed, the apps keep running, menu places, access and passes go, dashboard items stay with their last name and address, it is written to the Activity log), then ask for the password and a two-factor code; a wrong answer brings the question back with every tick kept. Both are all-or-none, an entry that is not this site's stops the whole thing with nothing changed, and a moved entry keeps its address, who may open it, its passes and its Caddy block and goes to the end of the other site's menu. The rows end in Manage only; **Delete** (it was "Take this app out from behind Bottleship's sign-in") is on an entry's own page. The Menu column says **In the menu** or **Hidden from the menu**, and **Add a subdomain** is a button beside the list's heading. A box in the table's head ticks every shown row and the bar counts the ticked ones (a small script; the **Tick all shown** link does the first without it). On a site's own page, entries of another site whose addresses are under its domain are offered with **Move these here**, which opens the same move question. The Subdomains header now matches Pages and Menu: title, a one-line lead, "How this works", then the tabs.
- **A box in a Settings form is no longer squeezed to a stub in Firefox (fix).** In the columns a plain Settings form flows into, Firefox ignored the minimum height of a field and drew it about 20px tall at some window widths (about 1660 to 1880px at the default text size, more when the browser's text is larger), as on an entry's own page, where "Who may open it" was clipped; the Maintenance page had a select drawn almost flat the same way. Text fields and selects now have their height set outright, to the same 2rem; textareas, lists, colour, file and range inputs are left alone. Chromium was never affected.
- **An admin without two-factor is told so, and is not offered a delete button that cannot work (fix).** The question before deleting an entry showed its button to any admin, but the answer needs two-factor, so pressing it ended on a bare "Two-factor needed" page. The question now says so, with the link to set it up, and the list shows no tick boxes. The words after deleting, and when taking over an address, now say that an address behind Bottleship's sign-in is shut at once and that Send should follow; where the entry has no gate in Caddy they say what they said before.
- **A site's main address is never added as an app entry by itself.** The sites found in Caddy and the Caddyfile import skip an address that is exactly the main domain or a site's domain, and the import page lists it as "Skipped: main address of …" with its box disabled. An address with other addresses of the same import, or existing entries, under it (a site that may not exist yet) is listed unticked with "Looks like a main address. Add it as a site instead"; it can still be ticked, and "Tick all" leaves it out. Adding the exact main address by hand is refused with the reason, in Add app and in an app's own settings. Names under a site's domain are added as before, and an app entry already sitting where a site or the main domain is added can still be taken over. Also: when taking over the main domain is refused, the Proxy page now shows the usual refusal.
- **A domain that is already an app entry can be taken over, for a second site or for Bottleship's own address.** When the only thing in the way of Add site or of the domain in Settings → Proxy is an app entry at exactly that address (Settings → Pages → Subdomains), the page now names the entry and says what happens: the address stops opening that app and opens the new site (or Bottleship) instead, and the app itself keeps running. If the address is behind Bottleship's sign-in it is shut at once, so Send should follow right after; otherwise visitors see no change until Send. One button removes the entry the same way Remove does and adds the site in one step; if the site is refused for any other reason the entry stays. It needs the second step, sends the entry's number so no other entry can go, and writes both steps to the Activity log. Entries under the domain stay, and an uploaded website or another site at the address is still refused.
- **Add site says where an address is already used (fix).** When a new site's domain is already a subdomain or an app (Settings → Pages → Subdomains), the refusal said only that one "already uses this address", so it read as though the site had been added and then lost. It now says where to look.
- **Your own limit for a drive's known fault (#593).** A drive with a few reallocated sectors that never change was marked "Watch this drive" for good. Hosts → Drives → Attributes now has **Your limits**: leave one reading of one drive alone up to a count, with a reason and who set it. The drive says "Healthy, within your limit", and warns again past it. The drive's own failing verdict always counts, and the limit is set aside when the running hours or the count say it is another drive.
- **Settings shows the exact build.** Settings and Settings → General name the version with the commit it was built from, such as 0.0.5 (15f5e13b), so two builds of the same version can be told apart.
- **Containers → Logs: a Display menu.** One icon beside Live holds how the lines look and which are read, as the approved picture: **Lines** (show times, wrap long lines, fold repeated lines, show which stream a line came from, highlight error lines, compact lines, Readable or Raw, text size Small / Normal / Large), **Filter** (Both streams / Normal output / Error output, and hide the lines that match the search) and **Keys** (single-letter keys **D** download, **C** copy, **I** details for the log last pointed at, only while no field has focus, with a switch to turn them off). The Times and Wrap buttons moved into it, so the search box has room again (and says "Search (Ctrl F)"). The looks are kept in this browser (a small cookie, like the folded menu) and work without the script: they are real form fields, and Apply sends them. Hiding matches and reading one stream are done by Ghostship (new feature `log_filters`; an older Ghostship says it needs updating).
- **Containers → Logs: line times follow your time zone (fix).** Lines were drawn in UTC while the custom range boxes used your zone; both use your zone now. A downloaded log stays in UTC.
- **Copy buttons work on plain http (fix).** Browsers give the clipboard to https and localhost only, so the copy buttons (the prompts for an AI, the logs' Copy log and Copy link, the new line button) were not even there for people who open Bottleship at home on http. One shared helper (`window.bsCopy`, in shell.js) uses the clipboard where there is one and otherwise a hidden box and the old copy command, puts the focus back, and says "Copied" only when it worked (the Logs screen now says it, too, for a moment).
- **Containers → Logs: the pane menu says whether an update waits.** Under Container, "Update available" or "No updates", from the last look at the registry; nothing is said when that is not known.
- **Containers → Logs: copy one line.** The line under the pointer shows a small copy button (one button, moved from line to line); a click copies that line as shown. It has no text of its own, so "Copy log" never holds it, and it appears only where the browser can copy.
- **Updating a container on Podman no longer fails over memory swappiness (fix).** On a system with cgroup version 2, Podman reports a memory swappiness of 0 for every container, and Ghostship copied it to the new one, which then would not start: every update was put back. The setting is now copied only where the system has it. Update Ghostship on the host to get this.
- **Hosts have a 1 minute view, read live.** The range menu on a host's Core, Network, Disk and Sensors tabs starts with **1 minute**: the last minute a second apart, drawn with the same charts. While someone looks, Bottleship asks that host's Ghostship once a second (any number of viewers share one ask; the page stops asking when the tab is hidden, after two minutes with nothing touched, and for five seconds after a failed answer). Ghostship keeps its own earlier readings for it, so the stored readings, alerts and history are unchanged, and nothing from it is stored. It has the processor (and each core), memory, swap, load, network and disk speed (with busy and wait), temperatures, fans, batteries and AMD graphics cards, and, where the host allows `containers`, each container's processor, memory and network, read apart from the host's figures through the engine's one-shot call (a few milliseconds each) every second for up to 16 containers and less often for more (every 2 seconds for 17 to 33, up to 3 for 50, the most it reads), which the page says in words. It leaves out drive health, services and NVIDIA cards (those need a program run or a slow read); the page says so. Container use costs the engine about 1 to 2 milliseconds of processor time for each container read. A host whose Ghostship is older leaves the choice out. One read costs Ghostship about 0.3 ms of processor time.
- **A container the engine gives no network count for says "not reported", not 0 B/s.** Podman gives none for a container on the host's network, and a 0 read as "no traffic". Ghostship now marks such a container (an older one doesn't, and keeps sending 0); the Containers lists, the Logs overview and the per-container charts show a dash or "not reported", the busiest-by-network list leaves it out, and the hours and days average only the readings that had a count. A container round read in the same second as the one before it is no longer lost from the 1 minute view.
- **Your account page lists the newest 20 sign-ins, with a Show all link.** The browser you are using is always the first line. An account that has signed in many times used to list every one of them (hundreds, with a Sign out button each). "Sign out everywhere" stays where it was.
- **The empty Network Analytics tab is hidden until it has something to show.** Its old address opens the Map.
- **Heartbeats can be changed, paused and tagged.** A heartbeat's own page has a form for its name, its wait and its extra time (its secret address, pings and state stay), a Pause or Resume button (a paused heartbeat is never late and tells no one, pings are still logged; resuming counts the next run from then), and the status checks' tags. The list finds a heartbeat by its tag too.
- **One time library for the whole program.** Bottleship and Ghostship now use jiff 1.1.1 (the 1.x line, a stable API for good) instead of 0.2; nothing changes on screen. The bundled time zone table stays, so a host without one still works.
- **A heartbeat can follow a schedule.** Instead of "every so many hours", a heartbeat can be given a cron schedule (five fields, for example `30 2 * * *`) and a time zone; it is late only when the next time of that schedule has passed, plus its extra time. The schedule rules are the `croner` library's (MIT, 5.0.2): a time the clocks skip is expected just after the gap, and a time they repeat counts once. The heartbeat's page shows when the next run is expected. Changing a heartbeat's times judges a late one again. With a schedule the extra time must be at least a minute, and a ping up to a minute before a scheduled time counts as that run, so a job a few seconds late or a clock a few seconds fast is never called late.
- **A heartbeat's pings can say more.** A job can end its address with its exit code (`/0` ran, `/1` to `/255` failed, the code shown in the log), add `?rid=` and an ID of its own to the start and the finish so overlapping runs are timed each against its own start, and POST a short text (the first 1000 characters are kept and shown as plain text, never written to a log).
- **A heartbeat keeps its history.** Besides the newest 100 pings, each heartbeat now keeps a count for each day (runs, failures, starts, late and stuck times, how long timed runs took) for 400 days. Its page shows them as a month, a cell for each day with what ran, failed or was late and the longest run, with earlier and later months.
- **A job that starts and never finishes is told.** A heartbeat can be given the longest a run may take; a job that said it started (its `/start` address) and has not finished by then is stuck: one alert, "A job started and didn't finish", cleared (with the usual "back") when it finishes. Off for every heartbeat made before, an hour for new ones.
- **A status check can look inside a JSON answer.** A web check's settings take a path (`status`, `data.state`, `items.0.ok`) and the value wanted there (text, a number, `true`, `false` or `null`); the check is down, with its own reason, when the answer isn't JSON or the value is something else. Up to 256 KiB of the answer is read for it.
- **A web check can ask through a proxy.** A web check's settings take an HTTP proxy (`http://host:port`, no password) for an address only that proxy can reach. A plain `http://` address is asked with its whole address on the request line; an `https://` one through a tunnel, with its certificate still checked here. The proxy itself is checked like any address Bottleship asks, and a literal address it never asks is refused even through a proxy.
- **A PostgreSQL check.** Add a check for a PostgreSQL database: Bottleship signs in with an account you give it and asks the one fixed question `SELECT 1`, nothing else. The account's password is kept sealed with Bottleship's key file, tied to that check, never shown again and never in a link, log or error; a check that fails says only whether the account was refused, the question failed or nothing answered. The connection goes to the one address Bottleship looked up and vetted, within the check's own time limit, and can be encrypted with the certificate checked against the system's trusted certificates. Make an account for it that may sign in and nothing else.
- **A MySQL and MariaDB check.** The same as the PostgreSQL check, for MySQL and MariaDB (port 3306): sign in, `SELECT 1`, nothing else. The encrypted connection trusts the certificates of the computer Bottleship runs on, and is made to the vetted address only.
- **A Redis check.** The same kind of check for Redis (port 6379): sign in and send the one fixed command `PING`, nothing else. The account may be left empty for a server that has only a password; with accounts, make one just for this check, allowed `PING` and nothing else. The database number may be given (empty is database 0); with one, the account must be allowed `SELECT` as well, or the check says its question was not answered. The encrypted connection trusts the certificates of the computer Bottleship runs on, the connection goes to the vetted address (the driver looks nothing up itself), and the password is kept sealed like the others. An account always signs in (with an empty password if it has none), so an account that does not exist is refused. A wrong or missing password is "the database did not accept the account or its password"; nothing the server says is kept. Tried against throwaway Redis servers: no password, a password, an account, wrong and missing ones, a database number, nothing listening, and an encrypted port with a certificate nobody trusts (refused).
- **A MongoDB check.** The same kind of check for MongoDB (port 27017): sign in with SCRAM-SHA-256 and send the one fixed command `ping`, nothing else. An account is needed (one with no rights is enough), and the field for the database is the one the account is kept in (empty is `admin`). It is a small client of our own, not the official driver, because that driver looks the name up itself and so would go round the address check, and ships a C crypto library and its own list of trusted certificates; this one connects to the vetted address, trusts the certificates of the computer Bottleship runs on, checks the server's nonce and signature, reads only short, length-checked answers, and keeps the hashing off the async threads. An account that has only SCRAM-SHA-1 (made before MongoDB 4.0) is not a wrong password and is shown as "the account can only sign in with a method this check does not support". Tried against throwaway MongoDB servers: right and wrong passwords, an account that does not exist, an account kept in another database, a SCRAM-SHA-1-only account, nothing listening, and an encrypted port with a certificate nobody trusts (refused), with a trusted one (up) and under a name it does not hold (refused).
- **Change a database check's account or password without losing its history.** A database check's own page has a form to change the account and the password. The check stays the same, so its history, tags and alerts stay (they follow its address, which the sign-in is not part of). The saved password is never shown: an empty password box keeps it (the page says so), a new one is sealed again for the check's address, and a box removes it for an account that has none (Redis). It needs the same two-factor step as adding a check, and the activity log gets the account and "a new password" (never a password).
- **SAS and SCSI drives show their error counters.** Hosts → Drives → Attributes was empty for them. It now lists the grown defects (sectors that went bad since the drive was made) and the errors met while reading, writing and verifying, corrected and not, with their history. A drive is one to watch above 0 grown defects or uncorrected errors and failing above 40 or 10, a count that grew in the last day is a warning, and your own limit can cover one, up to the count that means failing. A SAS flash drive shows how worn it is. Update Ghostship on the host to get this and the three lines below.
- **A drive's details say what it is.** Its firmware, how fast it turns (or solid state), its size, and its connection with the speed it runs at, and the speed it could run at when that is higher (a cable or port that holds it back).
- **Drive health says when it was read, and warns when it no longer is.** Each drive shows when it was last read, which can be days ago for one that sleeps. When the file from the host's SMART timer is missing, old or can't be used, the drives used to vanish from the page and their alerts with them; now the page says what is wrong and keeps them as they were last read, their alerts stay, and after an hour and a half a warning goes out (and an all-clear once it works again). A host whose drives give no health is told apart from one where nothing reads them. The script in the guide now stops when `smartctl` or `jq` is missing, instead of writing an empty list.
- **Up to 64 drives a host (it was 32).** The page says how many are left out past that. With many drives the attribute tables no longer fit in one report, and the last drives used to go without a table, a failing attribute included; they now take turns, a minute each, and what is wrong with a drive goes along in every report.
- **Containers → Logs: scroll up for older lines.** Scrolling to the top of a log (one container, a stack or a group) loads the next 200 older lines, keeping the line you were reading where it is, up to 2,000 older lines on the page (a time range reaches further). A merged log stays in time order. Nothing loads while the tab is hidden, and it is not noted again in the activity log (it is the same reading).
- **Containers → Logs: containers grouped by label are read together too.** A container in no compose project that carries a `group` label (`ghostship.group`, or the same label under the older prefix) is listed under that group in the Logs list, with **Read all** merging them by time like a stack. Who may read is the same rule as for stacks.
- **A container's labels, protection and memory kill are kept (fix).** Bottleship threw away what Ghostship said about each container except its name, image and state when it stored the list, so a `group` label never reached the Map, "protected" was never known, and an out-of-memory kill (137) was never shown as one. They are now kept, cut to size.
- **Containers → Logs: the volume chart and Previous / Next window.** A log read over a time range now shows the bars of lines per stretch (errors in red, each bar a link to that stretch) above its lines, and a fixed range has Previous window and Next window under the toolbar, as the container page already does.
- **An alert place can be tried before it is saved (#526).** Settings → Alerts has a **Send a test first** button beside **Add place**: it sends one test alert to the address you typed and tells you where it went, or why it could not, with the address still in the box and nothing saved. Before, the test only worked on a place that was already kept.
- **The Matrix guide says which Tuwunel versions have sign-in and what changes with MAS (#526).** Tuwunel's release notes first have OpenID sign-in in 1.5.0 and moved the redirect address in 2.1.0; a Synapse that uses Matrix Authentication Service sets sign-in up in MAS, not `homeserver.yaml`. Both are from the projects' own documents and are marked as not tried.
- **Containers → Logs overview: trend lines by the minute.** Each container's processor and memory use is now also kept minute by minute for a day, so the overview's last-day trend lines show real shape instead of one point an hour. Only numbers are kept, never anything from a log; a removed host takes its history with it.
- **Containers → Logs: up to four logs side by side, one row of controls.** The log fills the window to its bottom edge. One row holds the host, the search (Ctrl F, with a regex switch), how far back (including your own range), the levels, Times, Wrap, Live and Download; each choice applies at once and does something real. A **+** beside a container in the list opens its log next to the others (up to four, two by two); each log has its own **×**. Old `?pin=` addresses still work, and **Read all** still merges a whole stack. **Live** stops every log together, and no log is asked for new lines while the tab is hidden. The Containers menu folds to its icons like the main menu (the button at its top; kept in this browser only). Per-container disk speed is not shown: Ghostship does not report it.
- **Hosts show the 5 and 15 minute load, the file cache, and how busy each disk is and how long it takes.** The Load chart draws the 1, 5 and 15 minute averages (Ghostship always sent them; only the first was kept). Memory draws the file cache beside what is in use. The Disk tab has two new cards, Disk busy and Disk wait, for each disk. A host whose Ghostship is older, or readings made before this, simply leave the new lines and cards out.
- **SAS drives that leave out the temperature object now show their temperature.** Some SAS drives give smartctl no `temperature`, only the SCSI environmental report; Ghostship reads that as a fallback, and smartctl's own figure still comes first.
- **The Containers networks table shows each network's gateway, whether it is attachable, and its IPAM driver.** The gateway sits beside its subnet. A host whose Ghostship is older and does not send them shows the table as before, without those columns.
- **A site's domain may sit above addresses you already use (#577).** Adding a site at `example.org` was refused when an app, a subdomain or Bottleship's own address already sat under it (such as `app.example.org`), with a message that read as "already added". It is allowed now: each address keeps its own name, so the apps stay where they are. A domain under a site's own domain still goes in that site's Pages, under Subdomains. The Add site button sits with the Name and Domain boxes, not under the DNS card.
- **A second site that Caddy serves no longer says "Not live yet" (#579).** The menu and the Site details page took only the main site as live. A site now shows as live once Caddy is known to serve its domain: when Caddy's settings were sent with it in them (Server → Proxy), or when a visit for its address came through the proxy with Bottleship's key (so also with nginx, Traefik, or a restart by hand). A bare Host header never counts. A site whose domain changes, or that is removed and added again, starts as not live. Nothing is asked over the network while a page is drawn.
- **Slow-starting containers no longer fail an update.** After an update, a container that was still starting after two minutes was put back on its old version, even when its own health check allows more time. Ghostship now waits as long as that health check asks for, up to ten minutes. The same goes for Recreate and Edit.
- **Log lines with extra spaces or tabs between their fields keep their level.** In `time=…  level=error` or tab-separated fields the level was not read, so the log filter and log alerts could miss an error.
- **Harbour, Pride, Disability Pride and Autistic Pride are set aside for now.** They are no longer offered on the Appearance page and may come back later. A site already using one keeps it until it picks another theme.
- **Default: buttons, filters, badges and fields take the colour of the part you are in.** They have small corners instead of pill shapes, up and done are green, and high contrast keeps strong edges. The summary at the top of Status is a row of bars, one for each minute; each check keeps its own live trace.
- **Choosing a new password after a reset is the first thing on the page (#575).** Someone whose account an admin made, or whose password was reset, must choose their own password before anything else, but the form was folded shut far down the account page, so they looked locked out. It is now open at the top, and its first box says **The password you were given**.
- **Paper and Plain are removed.** They are no longer offered on the Look page. A site that used either, with any of Plain's eight colour sets, moves to Default by itself and keeps its accent, font, corners and motion; a person's own Plain colour set is cleared (migration 0211). A look from an older backup that names one of them shows as Default.
- **Default: the Appearance page matches the new look.** Options are buttons outlined in Settings' teal with the chosen one tinted, not grey circles; every Apply and Undo has the small corners and outline; sliders and colour boxes are teal; and the globe's controls show only when they matter (just Shown / Not shown while it is off, the colour box only for My own).
- **Default: a dashboard's buttons match Settings'.** Edit board, Save board, Add widget and Discard are outlined in the dashboard's violet with small corners, not the old pills.
- **Older dashboards get the finer grid.** A board made before 0.0.4 kept the old ten columns, half as many snap squares as a new one. It now has twenty, with every item where it was and as big as it was (migration 0210). A board holding an item over 12 squares tall, and a number of columns you set yourself (other than ten), are left as they are.
- **Default: the globe has its room on every dashboard.** A board with no checked app, and any board while being edited, had its items drawn over the globe. The space at the top is now kept there too, unless the board's top is turned off.
- **Tables shown on a page read properly (#523).** A card's name is bold again, not a small grey label; a chart's words stay their size on a phone instead of shrinking with the drawing, and a long amount no longer runs off the edge; the phone calendar's list of days has one rule between days, not two. On a table's rows page, Move up and Move down stay in their places on the first and last rows (greyed), so Delete is never where another row has Move, and the first column stays in view while a wide table scrolls.
- **Pirate is redrawn, with a light and a dark side.** It is one theme in the list, and each person's light/dark switch, or their device, picks the side, as for Default. The **light side** is built from a painted pirate dashboard over a teal moon and the ship: a painted beam with a crowned skull across the top, a plank side menu with a rope down its edge (with its own narrow pieces when folded), the page's title on a wooden sign hanging over the sea with a skull and a lantern, and the page below one sheet of burnt parchment with painted tabs, dark wood boards for notices and menus, and treasure along the bottom. Its gauges are brass compasses whose hand turns to the reading, with the reading on a ribbon, and a host's Overview shows its processor, memory and disk as three of them above the charts. The **dark side** is ported from the original Blacktide dashboard over its 4K night print with the red moon: the title in big ivory letters straight on the picture, the rope rail down the side with ivory symbols, a red brush under the current page and the red lantern at its foot, dark steel chart cases with star corners, and chart lines told apart by dashes as well as colour. Its gauges are steel watch cases with a red zone and gears whose hand turns to the reading (0 to 100) and eases there unless motion is turned down, and a host's Overview shows its processor, memory and disk as three of them above the charts (other themes keep to the charts). A site on Pirate moves to the new one by itself (migrations 0209 and 0212). Pirate's old colour sets are gone. High contrast gets the plain page on both sides.
- **The Tuwunel tile shows the server's version (#526).** Tuwunel answers the same version question as Synapse, so **Matrix (Tuwunel)** now shows accounts, rooms and the version. The Matrix guide now says how to sign in to Tuwunel through Pocket ID (its settings, and its callback address), and that a name that already has a Matrix account gets a new account with a random name on Tuwunel (a number on the end on Synapse), never the existing account. Found by trying Tuwunel 2.1.1 for real: alerts, an encrypted room, the tile, an invite's account and a first sign-in.
- **Alerts no longer show stray backslashes (#526).** An app or person with a name such as `my_app (4K)` arrived as `my\_app \(4K\)` in Matrix, ntfy, Gotify and email. Found by trying alerts against a real Matrix server.
- **Mastodon: "Sign-ups waiting" counts only the sign-ups that are waiting (#525).** The **Mastodon (with admin reads)** tile showed the number of accounts on the server instead. Found by trying it against a real Mastodon.
- **The Map shows visits, sign-ins and attacks by city too (#517).** With places turned on, **Visitors**, **Sign-ins** (worked and failed) and the new **Attacks** tab (security alerts and tries blocked for guessing) use the same globe as Streams, as circles or as heat. Open a city in the list, or press it on the map, to see what happened there; choose one person on Streams or Sign-ins; pinch to zoom on a phone. The one switch now covers all of it: the city is kept for 30 days at most (sign-ins no longer than their address), never the internet address, and the privacy notice says so. Country totals going further back are under **By country**.
- **The Map shows where streams come from (#517).** Activity → Map has a **Streams** tab: what is playing from the connected Jellyfin and Plex servers, each viewer's city, state and country, and an animated arc from each one back to your home. Playing, buffering, paused and just ended each look different. Pick a viewer in the list to bring them to the middle and zoom in; choose a globe or a flat map and one of five looks (Theme, Blue oceans, Wireframe, Dots, Night); look at now or the last 24 hours, 7 days or 30 days. It is **off until an admin signed in with two steps turns it on** (turning it off and setting where home is need the same): what is played is then kept for 30 days (user name, device, title and times, plus the city for viewers away from home), shown to admins only and named in the privacy notice; the internet address is not kept, nothing is looked up online, and turning it off deletes this from Bottleship (backups made earlier still hold it). Behind a proxy, Jellyfin needs the proxy under Dashboard → Networking → Known proxies. The image now carries DB-IP's free city list (about 60 MB to download, 125 MB on disk).
- **Motion: how pages move is now a choice (#547).** Settings → Appearance has a **Motion** list beside Font and Corners: None, Sharpen, Glide, Drift, Bounce, Fade, Sweep, Iris, Turn, Tide, Warp, Glitch, Stamp, and five pixel ones: Melt, Downpour, Crumble, Pixelate and Dissolve. Each built-in theme starts with one of its own (Default keeps Sharpen; the other themes, which did not move between pages before, now do), except Autistic Pride and Disability Pride, which are still on purpose and start with none. You can pick another or none. A theme package may name its motion with `"motion"` in its theme.json. Titles and rows come in when a page arrives, not again when a live list updates. Nothing moves for a device that asks for less motion or with **Less motion** on the account page.
- **Default: a globe at the top of a dashboard.** A real Earth turns slowly behind the line that says how your apps are. Settings → Look has it shown or not, four ways of drawing it (coastlines, solid land, countries, dots), where it sits, its colour, size, strength and turning speed. It holds still with less motion and is left out with more contrast.
- **Found apps: Add keeps the app, and 22 more are recognised (#522).** Pressing Add on a found app now keeps it chosen on the form; before, only eight kinds stayed and the rest opened on "Choose an app". The form says which host and image it came from and where that app keeps its key, and each row shows the image. A container known only by its port is one row instead of one for every app that uses that port. An app open only on its own host is no longer offered as one press. Home Assistant, Netdata, Glances, Ollama, Nextcloud, Forgejo and Gitea, Komga, Audiobookshelf and 14 others are now recognised by their image. The privacy notice now says something runs that it cannot speak for when that is an app Bottleship only recognises.
- **Default: the old arc is gone.** The globe replaces it, and so does Look's choice to keep it behind the globe.
- **Default: a globe at the top of every page.** A real Earth in the colour of the part you are in turns slowly behind the top of every page with the menu. Only the coastline in view is drawn, and a machine that can't keep up gets fewer redraws and plainer lines, so the page stays quick. Settings → Look has it shown or not, four ways of drawing it (coastlines, solid land, countries, dots), where it sits, its colour, size, strength and turning speed. It holds still with less motion and is left out with more contrast.
- **Tables: editing a row no longer wipes a date that has a time (#523).** The row's date box could not hold a time, so it opened empty and saving any change cleared the date. Each date now has its own optional time box under it, which is also the first way to type a time in the form. The **Show on a page** box names which view each line is for, the page editor's **Make this with AI** box offers the rules as `AGENTS.md`, and one row with no date is no longer counted as "1 rows".
- **Containers switched off on a host no longer look like they are running (#520).** The host's Containers tab and the Hosts table kept the old list, with Start and Stop buttons. Bottleship now forgets it and the tab says how to switch containers on. Where a list is kept because Ghostship could not read a new one, the Containers and host pages now say it may be out of date and when it was read. The pairing page asks **How do your apps run?** and shows only the answer you open. The guide covers Docker's firewall blocking root Podman.
- **Default: widgets take their menu icon's colour.** Calendar, Countdown and Bookmarks are orange (like Hosts), Missing and queued media and Requests red (like Status), Downloads, DNS and the visitor map green (like Containers); the light across the top of dashboards is violet (like Dashboards), and the Map tab's is yellow like the rest of Activity. The colours are at full strength: each tile's edge and title is the same colour as its menu icon, with a stronger glow (in light mode titles are darkened so they can be read).
- **Activity is a menu item, with the visitor counts and the map as tabs.** Admins get an Activity item in the menu (after Status) that opens the log of who did what; its tabs are Activity, Visitors (the counts, top pages, counted links and funnels) and Map (visitors and sign-ins). It needs no Ghostship, so it shows before any host is paired; members never see it. Like every item it can be moved or hidden under Menubar. Activity and Visitors are no longer in the Settings menu (the settings search still finds them), and every old address still opens the same page, now under the tab bar. A saved menu gets the new item after its own items, by a migration that only widens the list of allowed items.
- **Glances 5 works.** Glances 5 (released 2026-12-05) answers only under `/api/5`, so the Glances tile and its uptime check failed against it. The connection now asks `/api/4` first and `/api/5` when that isn't there, reads 5's disk list, and checks uptime on `/status` (4: `/api/4/status`). Glances 4 keeps working. Glances 5 also answers only its own machine unless started with `-B 0.0.0.0`.
- **Ghostship's own log says a refused socket in words (#549).** When Ghostship may not open the container socket, its console line used to end in a raw `[socket {...}]`. It now says the same plain sentences `ghostship status` prints: the socket it tried, its own account, who the socket belongs to, and what to do. The raw form is still what is sent to Bottleship, which keeps it apart.
- **Settings stays at the bottom of the menu in every theme (#550).** The bottom group of the menu is pinned to the bottom edge of the screen by the shared menu rule, not by each theme: on a short screen it sits there as before, and when the menu is taller than the screen the list scrolls while Settings stays in view, on a backing in the theme's own page colour. Starship's slightly smaller menu padding is matched, and Default keeps its own solid backing.
- **A refused container socket reaches the host page again (#549).** The facts about the socket were stored with the sentence, which is limited to 300 characters, so saving the problem failed and the page showed nothing. The facts are now kept in their own column (migration 0202) and the sentence stays short.
- **The pairing steps end with a check that Ghostship can open the container socket (#549).** Each way in (rootful Podman, rootless Podman, Docker) ends with `podman exec ghostship ghostship status` (or `sudo podman ...`, `docker ...`). With the container list allowed, `ghostship status` now also says whether its account can open the socket, or, when it can't, the same facts the host page shows (path, account and groups, the socket's owner, group and mode) and exits with an error. Documented in docs/GHOSTSHIP.md.
- **A socket Ghostship may not open says what it found, and what to do (#549).** Besides "Ghostship isn't allowed to open Podman's or Docker's socket. The account Ghostship is started as needs access to it.", the host page shows the socket path it tried, Ghostship's own account and groups, and the socket file's owner, group and mode, then one sentence naming the fix (put that account in the socket's group, restart Ghostship, Check again), or, when the file's mode already allows the account, that something else (such as SELinux) is stopping it. A line says the "What this host allows" ticks are a separate list. What Ghostship couldn't read says "unknown". The wording is pick A on the review page. Problems up to 900 characters are kept now (300 before), so the facts fit; an older Ghostship's wording is still recognised. The facts (socket path, account, groups, mode) are shown only to an admin who passed the second step; a password alone sees the sentence and the one fix.
- **The top bar's strip of pages and subdomains is named the way the admin picks.** Settings → Look has a new "Top bar: pages and subdomains" choice: a letter and the name (the default), a letter with the name on hover, or the name only. Items without a picture of their own get their first letter on a colour. When the names do not fit, long ones are shortened, then the last items go under More; the page you are on always stays in the strip, and with a letter and the name, fewer than four names left means letters only. Without the script the strip is drawn as before (six items, then More).
- **Starship is on the theme list.** The Star Trek-style theme is no longer held back: it is offered on the Look page like every other theme. It is still being worked on.
- **Starship's frame closes on the left.** The coloured column runs unbroken from the last menu link down to Settings and curves into the bottom bar, where it broke off into black before. Signed-out pages, which have no menu, get the closed frame too. Phones are unchanged.
- **Cyberpunk has its own dials.** Processor, memory, disk and heat are segmented neon dials in the colours of the chosen set, amber or red when a limit is near. A host's own page opens with the processor as a large dial between memory and disk. High contrast keeps the plain rings.
- **Cyberpunk's heartbeats and history glow.** Heartbeat lines, check bars, history charts, busy strips and meters take the neon of the chosen set, with the bars as square cells in a lit slot. Slow, missed and down checks keep their own colours, stripes and words.
- **Cyberpunk: pixel lettering, more circuits, and pulses running through them.** Every word is in a pixel font. The board behind the page is redrawn with bundles of wires between its chips and shows more strongly, and 24 more pulses of light run along those wires. A host's three dials are wired together with a chip at each end, cards have legs and traces at their corners, and wires run down the menu and under the tabs. The **Cyberpunk's circuit board** settings start at the new strengths and lines and chips can go to 60; a board you set yourself keeps your numbers. With less motion the pulses are gone, and high contrast leaves out every wire.
- **Security: Wasmtime 50.0.5.** The WebAssembly engine that code plugins run in is updated from 50.0.4 for three advisories (RUSTSEC-2026-0691, -0692 and -0693: a stack limit for nested fibers, a stack pointer in Winch's table.copy, and missing stack roots in garbage collection).
- **A Users form can't act on the wrong person any more.** Every form that acts on one person (save the row, delete, a new password, email, access, an app account's new password or removal) now carries their name next to their number, and refuses with "That account changed since the page was opened. Reload the page and look again." if that number now belongs to someone else (a person was deleted and the number was given to the next new account while a page was still open). A form made before this change is let through as before. The form also carries when the account was made, so one deleted and made again under the same name is refused too.
- **Settings pages are compact (#548).** Every Settings page now has one header line, its sections side by side under a small-caps heading and a rule instead of boxes, denser tables, and ticks and links in rows, so most pages fit without scrolling on a desktop. Email groups its fields (Sending server, Sign-in, From) and folds the encryption and link-address settings under a one-line summary. Cloudflare puts the token on one row, picks Off, Tunnel or Direct with one button each and explains only the chosen one, and folds the permissions and the names it publishes. Phones keep the stacked layout and the touch sizes.
- **Users: which invite each person came with, which apps they have accounts in, and one app account at a time.** Each row shows "Invite of <day>, by <maker>" (linking to that invite in the Ended list; nothing for people added by hand) and a small chip per app they have an account in. On a person's Change access page, "Accounts in apps" lists those accounts, each with its own New password (shown once, to the admin only; for apps that allow it: Audiobookshelf, Komga, Synapse, Jellyfin, Immich) and Remove from that app, which leaves the other accounts alone. Admins only, after the two-step sign-in, logged without the password, and a Co-Admin cannot act on someone who outranks them.
- **A container stopped on purpose no longer reads as an error.** An exit code of 0, 137 or 143 (what `docker stop` and a slow stop leave behind) shows as "Stopped" in the header, the list chip and the Problems count; any other code still reads "Stopped with an error". A 137 that the engine says was an out-of-memory kill reads "Stopped: ran out of memory" and counts as a problem. The Events note for a host that doesn't allow events now says what has to change.
- **Network: the Hardware Map has one compact tool bar.** Zoom, download and hide-panel are one row, and the intro words sit behind "How this works", so the canvas starts higher.
- **Network: the mouse wheel scrolls the page again, and a click enlarges a device.** On the Map and the Hardware Map the wheel no longer zooms (drag, pinch, the Zoom buttons and the keys stay). On the Map, clicking a device opens its box into a tall card holding all that is known about it: kind, maker and model, addresses, host name, MAC, what it connects through and on which port, Wi-Fi network and signal, VLAN, firmware, traffic now with a small history line, first and last seen, how long it has been up, the open ports found, and **Open details**. Click it again, click the empty map or press Esc to close it. The traffic flow stays at full strength while a card is open. It works from the keyboard, at phone width, in high contrast and with less motion.
- **Network: the diagram tab is now the Hardware Map, a workspace.** The canvas takes the width with a panel at its right (counts of what is on the map, the devices not on it yet, and the editor of the device you click; double-click opens its page). The panel can be put away and the choice is kept in this browser. On the Map, when the tree is too wide for the space, the options panel is put away at first so the whole tree shows.
- **Network: a device that is a container links to its container page.** A container with its own address on the home network (macvlan or ipvlan) shows a "Container page" link in the device list, beside the "Host page" link of a Ghostship machine.
- **Network: the map's options panel can be put away.** A "Hide options" button on the map gives the map the full width (at 1440 the whole tree fits); "Show options" brings the panel back, and the choice is kept in this browser.
- **Join pages: steps before joining, and a Next that waits.** Besides the guide a new member reads after joining, an admin can write steps that are read on the join page before the name and password (for everyone, or for the apps the invite gives accounts in). A step can ask that the Next button waits until its own button was used; that is a reminder in the browser, not a lock. Steps can be grouped into named sets (for example one for family and one for a book club), and an invite chooses which set its new person reads. A waiting invite can be changed in place (link time, access time, groups, apps and each app's choices); the change applies to people who join afterwards, and the code itself can't be changed.
- **Invites: Join pages is a page of its own, as drawn.** It lives at Invites → Join pages (the old Welcome guide address goes there). Steps are one-line rows (number, title, who sees it, button, Next waits) with Move up, Move down, Edit and Delete; one row opens in place to edit, and a preview beside the list follows what you type. Two lists, Before joining and After joining; sets are a switch (Standard and each set, with counts, Rename, Delete, New set). Under the text box the words that fill themselves in are listed: `{site name}`, `{username}`, `{app name}`, `{app address}` (a word with nothing to stand for becomes a plain phrase; other braces stay as typed), and they work on the join page and in the guide. Ready-made steps in general words (House rules, Your account is ready, Ask for help, Join the chat (opt-in), Install the app for an app, and Make a request in the request app only when one is connected); the chat step says the chat name is shared with the people who run the site. "Put back the starter steps" adds the starter steps that are missing. Download the steps as a file (words, buttons, sets only: never invites, people or apps) and load one (all or nothing, added after the steps there).
- **The "someone joined" alert says which invite and which apps.** For an account made with an invite link, the alert adds a line: "Joined with the invite made by <maker> on <day>. Accounts in: <apps>." (an invite has no name of its own, so its maker and day identify it). The in-app notification list shows the same line. The event that programs and plugins hear still carries only the name.
- **Invites: the address people use for an app.** A connection can be given the address people open the app at (`jellyfin.example.com`, `192.168.1.5:8096`), for apps that have no Bottleship gate. The join page shows it next to the app instead of nothing, and never the address Bottleship itself uses inside the network. An app behind a gate still shows the gate's address. The Apps list shows it under the app's own address, and removing an app that waiting invites also make accounts in says how many first: they keep working, but no longer make an account there.
- **Apps: Test, and a test when an app is added.** The add and change form has a Test button that asks the app once with what is typed (nothing is saved) and says what it answered: a few lines it returned and the libraries it holds, or the problem in plain words. Adding an app saves it and then asks it once, and says "Saved. Bottleship reached the app." or "Saved. Bottleship could not reach the app:" with the reason.
- **Invites: the list's search bar stays on one row.** The search box says "Search invites", it can get narrower, and a page with a list bar keeps the whole width even while the list is empty.
- **Invites: an app's choices can be kept as the defaults.** When you make an invite that gives an account in an app, a box under that app's choices (downloads, live TV, devices at once, libraries) keeps them as what new invites start with for that app. Ticking it with the app's own choices puts them back. Only the starting point of the form changes: invites already made keep what they were made with.
- **Home after joining.** Someone who is signed in is no longer told to ask for an invite link on Home. When an account was made for them in an app and they have not seen its one-time password yet, Home says so and links to their account page until they have. The sign-in setup's refusal of spaces in the first name now says why (Bottleship is not connected to Jellyfin yet, and names can have spaces once it is).
- **Invites: the waiting and ended lists use the shared list.** One list with a Waiting / Ended switch (each with its count), a search, sortable column heads, a Columns menu and paging, like Users. A new Steps column shows which set of steps an invite uses. The ended list is no longer cut off at 100.
- **Network waits for a paired Ghostship.** Like Hosts and Containers, Network shows in the menu (and Settings → Network links to the map) only once a machine has paired. Dashboards and Status still show without one; router sources in Settings → Connections still work without one.
- **Tracearr support was removed.** Bottleship is about website safety and server upkeep and monitoring; Tracearr is about who is streaming media, which is not. A saved Tracearr connection (and its key) is deleted when you update, a board item that used it reads "unavailable", and a Homarr import lists a Tracearr item as no longer supported. Streams still shows what Jellyfin and Plex are playing.
- **Network: a past time on the map is honest, and the map fits better.** Pressing a time on the history chart shows a device with no history for that moment as "no reading" (grey, dashed link) instead of offline, and the filter counts say they are for now. The map is taller on a desktop, opens clear of the zoom buttons and shows more of a wide tree, a lone chart card spans the row, and longer names are no longer cut.
- **Network's internet history uses the shared chart cards**: Internet traffic, Latency and Packet loss sit side by side under the map, over 1 hour, a day, a week or a month, as averages or highest values, with the values under the pointer. Pressing a chart still shows the map as it was then.
- **Invites: one link, one person (Stage 5).** An invite link is for one person, with a code Bottleship makes, and works for 1 to 7 days (1 by default). A link left open longer says on the form that it is easier to misuse and that one day is safest. Older invites that let in several people, have no end or have a code an admin typed keep working as they are; new ones can't be made that way. Invites has its own tabs: Invites, Join pages and Apps. An invite can also choose what the account gets in an app (Jellyfin: downloads, live TV, how many devices at once, which libraries), the waiting list can be searched and shows each invite's apps, and **Make another like this** fills the form the way an earlier invite was made (the code itself is never kept, so a new one is made).
- **Containers is a menu item again.** The left menu is Dashboards, Hosts, Containers, Network and Status. Containers sits on its own, not as a tab of Hosts; it shows once a host that allows containers is paired. Home still leads from the logo. A menu you saved keeps its order, and Containers joins it at the end if it was not in it.
- **Network devices as one full-width list** (#517): the Clients tab is one table under one strip with the search, the count ("13 of 18 devices") and a spreadsheet download; kinds, addresses, makers and networks are pills, an empty value is a dash, a column no device has a value for is left out, and last seen reads "4 minutes ago" with the time on hover. The Gear tab matches it.
- **Settings sits at the bottom of the menu in every theme.** Dashboards, Hosts, Network and Status stay at the top and the Settings gear goes to the foot of the menu, folded or open, on every page. (Only Default had it before; the other themes showed it right under Status.)
- **Default moves.** Going from page to page, the top bar and the menu stay still and the page comes in out of a soft blur; a page's title sharpens and its tiles, rows and settings rise in one after another; menus open with a short slide. Page-to-page works in Chrome, Edge and Safari (others change page at once, as before). Nothing moves with **Less motion** on your account page or on a device set to reduce motion.
- **Every Settings page is more compact on a desktop.** Tighter headings and intro lines, shorter boxes and buttons (still full-size on a phone), denser tables, and long runs of tick boxes laid out in columns, so each page scrolls far less.
- **One host's settings are compact, and changing what a host allows says what happened (#548).** Settings, Hosts, one host is now about a quarter as long: the graphs, live numbers and the container and service lists are gone from it (they are on the host's own page, behind **Open this host**), and what is left sits in two columns. What the host allows is a grouped grid of all its words, with the ones only the host can set greyed; the code and Save share one bar, and what came of Save (saved, or refused and why) is shown right there, with your ticks kept after a refusal. If Ghostship cannot read the container list, the reason is still shown at the top of the page.
- **Ghostship lists the virtual machines of a libvirt host.** With the new machine-only word `vms` in a host's own `GHOSTSHIP_ALLOW`, its Overview lists the KVM/QEMU machines libvirt has, with state, processors and memory and the address the network knows each one at, and Network → Workloads shows them in the host's card. It is read only: Ghostship uses libvirt's read-only socket (you mount just that socket into its container), no `virsh`, no SSH, and libvirt itself refuses any change. libvirt gives no addresses or guest-agent answers over a read-only connection, so a machine's address comes from the devices the network already knows, matched by its network cards' hardware addresses. Proxmox is not read this way. The questions follow Scanopy (see THIRD-PARTY-NOTICES.md).
- **Ghostship recognises cameras, remote desktops, UPS monitors and VNC, and warns about a VNC with no password.** With `identify` in a host's own `GHOSTSHIP_ALLOW`, the daily service check also asks port 554 (a camera stream), 3389 (remote desktop), 3493 (a UPS monitor) and 5900 (VNC) their protocol's first step, never signing in (MQTT is left out, since even asking means signing in). The device's page marks the port **Recognised**. A VNC server that offers no sign-in at all raises the alert "A device answers where it shouldn't" the first time it is seen; one that asks for a password never does. The questions follow Scanopy (see THIRD-PARTY-NOTICES.md).
- **Security: Bottleship's sign-in now covers `handle` and `route` blocks too.** In a Caddyfile site with `import bottleship_gate` *and* `handle`, `handle_path` or `route /path` blocks, Caddy ran those blocks before the sign-in, so what was inside them was open to anyone with the address. A site with only the gate line and a `reverse_proxy` was never affected. **After updating, press Send to Caddy again** (Settings → Proxy); until then nothing changes.
- **Import your Caddyfile.** Settings → Import reads the sites in your Caddyfile and adds them as apps, in the menu or on a dashboard, as you choose each time. You see each one's address, where it leads and what asks for a sign-in now, and choose who may open it. Then it can switch the sites Organizr guards to Bottleship's sign-in: you see the changed lines first, and nothing else in the file changes.
- **Import straight from your server.** The Import page starts with the apps it found on your hosts: Uptime Kuma, Homarr, Homepage, Portainer, Dozzle and Caddy. Press **Import** and Ghostship copies that app's one file over; the app keeps running, and the copies are deleted straight after. The host must allow it with the new word `app_files` in `GHOSTSHIP_ALLOW`, which only someone on the host can add, because such a file can hold passwords. Update Ghostship there first.
- **Every import is in two places**: on the Import page, and as a link on the page it fills while that page is empty.
- **A new look for Default.** Near-black, or mid grey for anyone who picks light, and lit by colour: each app lights its own tile from below, with its picture exactly as its makers drew it; each kind of dashboard item (calendar, downloads, hosts and so on) has its own colour; every page icon has its own colour, in the menu, the Settings list, the page tabs along the top and the header; and Dashboards, Hosts, Network, Status and Settings each have a light of their own at the top of the page. The top of a dashboard says how its apps are and which were down in the last 24 hours; a board's settings can turn that off (**No summary at the top of this board**). With **icons on one colour**, Default keeps its earlier, quieter look. With high contrast the light and the fades are off. Themes made with Theme Template keep their own look.
- **Your background picture shows on the Default theme again.** The sign-in and public pages kept Default's plain background over it. A device that asks for more contrast now really gets no picture.
- **Screen readers name every password box on the account page.** With two passkeys, or two ways to sign in, only the first row's **Current password** box had a name.
- **Sign-ins on the Map (#517).** The Map (Visitors → **See the map**) has **Sign-ins** beside **Visitors**: where people signed in to Bottleship from, by country, for everyone or one person. Press a country to see it closer, with who signed in from there, when and how. Nothing new is kept: it shows the sign-ins the privacy page already tells people about (30 days in full, then the country for up to a year). Streams and blocked visitors are not on the map, because Bottleship doesn't keep where those came from.
- **The Map is one flat map again, instead of a globe** (#517): a globe always hides half of the world, and the map shows every country at once. It has finer coasts, small places like Singapore and Malta, a ring round countries too small to see, zoom buttons and dragging, and the list of countries beside it. Visitors and Sign-ins look the same. Countries with fewer than five visitors say so instead of their number.
- **Extra Caddy lines for Bottleship's own address.** Settings → Proxy → More has a box for lines that go first inside the block that sends your web address to Bottleship, for things that must answer on the same address, such as Matrix's `/.well-known/matrix/` files (a second block for the same address would clash). Caddy has to accept them before they stay; lines that could leave Bottleship's block or name an `X-Bottleship-` header are refused first, and what you typed stays in the box. Admin only, with the two-factor code. The activity list says they changed, never what they said. Guide in **CADDY.md**. This is the part of the old "manage Caddy sites" plan that the Caddyfile editing in 0.0.4 couldn't do; adding, changing, removing and putting sites behind the sign-in is already done there.
- **The privacy page says what nine more apps keep about people**: Plex, Emby, Tautulli, Jellystat, Seerr, Sonarr, Radarr, Lidarr and Prowlarr, when they are connected or found running on a host. Each sentence comes from the app's own source or official documentation; where that doesn't say how long something is kept, the page says so. Emby, Tautulli and Jellystat are recognised for this only: Bottleship can't connect to them yet.
- **Dashboard items say more at a glance**: Status checks shows each check's last 30 results as bars, like the Status page (you can switch them off); Hosts and a host's own card show the last 24 hours of processor and memory as a small line; Air quality shows the index as one large number with its last 24 hours under it; Countdowns shows the date, and a progress bar when you add `| from 2026-12-01`.
- **News is named after the feed's own title** when the connection was only named after its address, as an import does. A name you gave stays.
- **Left out of the 0.0.4 notes: Mastodon.** Add a **Mastodon** tile under Settings → Apps (version and people active this month), or **Mastodon (with admin reads)** to also show reports and sign-ups waiting (its token needs `admin:read:reports` and `admin:read:accounts`; one without them is refused, and the page says so). Admin → Notices can also **post a notice to Mastodon** (a token with only `write:statuses`; off every time, only for notices meant for everyone, each post in the activity log, never an alert). A guide ([MASTODON.md](docs/MASTODON.md)) also tells how to sign in to Mastodon with a Pocket ID account. Tried only against a made-up Mastodon, not a real one yet.
- **Left out of the 0.0.4 notes: Matrix.** A Matrix room is a place for alerts (`matrixs://TOKEN@your.server/!roomid:example.org`; the room's id, not an alias). Send a test first. The alert is plain text and mentions no one, an encrypted room is refused with that reason (Bottleship can't encrypt yet), and a retried send never shows the same alert twice. The Synapse tile shows rooms and version. Tried against a real Synapse and a real Tuwunel (what, in [MATRIX.md](docs/MATRIX.md)); retries and "slow down" only against a made-up server.
- **Tables: events that last several days.** A table's calendar can take a second date field as the end of an event, so one that lasts days is on each of them (`{{block events calendar from=start until=end}}`, `until="end"` on a tag, and an "Ends on" choice on the table's own calendar). A row with no end, or an end before its start, is on its first day only, and no event is drawn on more than 62 days after its start.
- **A switch that can't be read says why, with one fix.** When a machine's Ghostship can't read a switch it was told to read over SNMP (**Which switch port a device is on**), the machine's Overview now names the switch and says what's wrong and what to do: no answer (address, SNMP switched off, wrong community, UDP 161 blocked), an error, too slow, or an empty table of which device is on which port. It clears by itself when the switch is read again. Needs Ghostship updated on that host. Only SNMP so far; the sweep and the service check don't explain their failures yet.
- **OPNsense, pfSense and MikroTik give the network map its devices.** The OPNsense and pfSense app connections now also read the firewall's ARP table (OPNsense: with each device's name from its DHCP leases and its maker; pfSense: plus its DHCP leases), and there is a new **MikroTik** app (RouterOS 7.1 or newer) that shows its version and reads the DHCP leases and ARP table, so the devices on those networks show on **Settings, Network**, merged with the other sources. Reads only; a key that can't read a list keeps showing the rest and adds no devices from it. Short guides, with a read-only user for each, in **NETWORK.md**. Tried only against the answers each project documents, not a real firewall or router.
- **More ports named, and an alert for telnet or an open Docker API.** The daily service check now also knocks on telnet (23), DNS (53), NFS (2049), camera streams (554), printing (631), MQTT (1883), a Docker API (2375) and UPS monitors (3493), naming each by its usual use only. A device with **telnet** open, or answering `/version` on port 2375 like a **Docker or Podman API with no password** (with `identify` on the machine too), raises a new alert, **A device answers where it shouldn't** (**Settings, Alerts**; ticked for a service that already hears of a known device's new port), once the first time and for any device. Update Ghostship on the host to see the new ports. Other probes (printers, cameras, MQTT, UPS, VNC and remote desktop without a password) aren't done yet.
- **Which switch port a device is on, over SNMP.** A machine whose own settings have `snmp` in `GHOSTSHIP_ALLOW` and the switches in `GHOSTSHIP_SNMP` (`core=192.168.1.2@community`, private addresses only, at most 8) now reads them every five minutes, and a device's page says **Plugged into: core-switch, port 7**. Ghostship sends only read requests (GET-BULK, never a write), the switch's read password never leaves the machine, and only short plain names and hardware addresses are sent. Needs Ghostship updated on that host. Only SNMP v2c; VLANs, spanning tree and some makers' quirks aren't read yet. Tried only against a made-up switch, not a real one yet.
- **A device's certificate, read by the service check.** On ports 443 and 8443 Ghostship now also starts the secure handshake and reads the certificate the device shows: who it is for, who issued it and when it ends. The device's page shows these three facts, and a device you marked as known alerts at 3 weeks, at 1 week and when its certificate has ended (a new alert, **Settings, Alerts**; ticked for a service that already hears of a known device's new port). Nothing is sent and who signed it is not checked. Update Ghostship on a host to use it; the host's page says when it is too old. Tried only against made-up certificates, not a real device yet.
- **The Starship theme fits the new frame**: its curved corner, menu blocks and coloured bars line up with the menu and top bar that 0.0.4 brought, wide, folded and on a phone, and pages scroll under the bars instead of across them. It stays off the theme list until its pictures are approved.
- **Make your own theme in the browser**: Settings → Appearance → **Theme Template**. Pick three colours for light and three for dark; Bottleship works out the rest, readable, with a sample beside the form. Add a picture for each side, on the sign-in screen and public pages or behind every page; it is dimmed as much as the words need. Keep up to 10, copy them, and save or open them as a file.
- **Make a theme or custom CSS with AI**: two texts to copy on the Appearance page, with the rules a Bottleship theme or stylesheet must follow. Paste the AI's theme back in; Bottleship checks it. Bottleship itself never contacts an AI.
- **Theme packages** can be up to 10 MB (was 6 MB) and hold a second picture for the dark side (`background-dark`).
- **A container list that can't be read says why, with one fix**: when Ghostship can't open Podman's or Docker's socket (not there, not allowed, not answering, too slow), the host's page shows that reason and the one thing to do. What the engine itself said is folded under "What it said". A **Check again** button asks that host to read its containers again (once Ghostship on it is updated); it asks for no password and changes nothing on the host. Before, it showed the engine's raw words.

### Known limits

- **The security has not been independently reviewed yet.**
- Images are for x86 only, so a Raspberry Pi can't use them.
- An update can't be undone without a backup: 0.0.4 can't open the data once 0.0.5 has started.
- People sharing one address are stopped together after five wrong tries. Behind a Cloudflare
  tunnel, turn on real visitor addresses (Settings → Proxy), or this covers every visitor.
- "Home network only" has been tried from one phone network, direct and through a Cloudflare
  tunnel. Other networks and proxies have not been tried.
- Touch dragging on a real phone and a real screen reader have not been tried.

## 0.0.4 (2026-12-16)

### Updating from 0.0.3

- Make a backup first (Settings → Backups). Your data is updated by itself at the first start.
- **Update Ghostship on every host too.** On a host with Podman, change its file as
  `docs/GHOSTSHIP.md` says (the socket's folder instead of the single file), so it finds Podman again
  after Podman restarts.
- A website that isn't open to everyone may show fewer table values than before: see "Tables on
  websites" below.

### What's new

- **Home and Containers are no longer items of the left menu.** The logo leads to Home; Containers is under Settings → Containers and on each host's page. A menu saved with them loses only those two and keeps its order. A member with nothing to choose no longer sees an empty menu table on their account page.
- **A whole-project review's findings fixed.** An app link on a line (Sonarr's and Radarr's "open this in the app") is the app's home address, so only admins get it, also on a public board. Opening the join page's form with a made-up code shows nothing about the server (no about text, no rules) and counts as a wrong try. The setup script refuses a folder, its sites folder or its admin folder that is a link, and undo takes such a link out without following it. `ghostship pair -` reads the code from standard input, and the setup script uses it, so the code is in no process list. Changes to the join page's about text and rules, the privacy page's own text, and a group's start page are in the activity log (the texts are not). One address can add at most 2,000 new visitors a day to the visit counts, so it can't fill the day's room. Checks are kept a week, as the public status page's past incidents say (the two days before were too few for it).
- **Tables on websites: a security review's findings fixed.** *This changes what some private sites show:* `{{bs:table.field}}` on a website is now filled only when everyone who may open that website may also see the table (the table is open to everyone, or has the same access as the site), not by whoever is looking; an admins-only table never is. Before, whoever could put a page on a site could read an admins-only table through an admin who opened it. A table set to "signed-in people" no longer fills a site for one group or rank. Also: a page of unfinished `<bottleship-block` tags no longer makes reading it slow, a tag longer than 4,000 characters is no tag, the tables drawn into one page may add up to 4 MB and a list or cards draw a table's first 300 rows, tables are no longer copied again for each tag, filling happens off the threads that answer requests, `/data/<table>.json` and placeholders say nothing while the table's plugin is off, a filled private page keeps `no-store`, switching incoming notices on or off asks for the password and is written in the activity log, and full-screen own HTML pages get their table tags filled.
- **A table shown as a chart** no longer makes the whole page scroll sideways.
- **Status opens fast with many checks**: it read every result kept to show the last 48 of each; with 200 checks that took over a second.
- **Passkeys use a maintained library in the browser, and offer themselves on the sign-in page**: the browser part of passkeys is now SimpleWebAuthn's (kept in Bottleship, no download from elsewhere) instead of our own conversion code. Passkeys that are already added or made for another address now say so, instead of "didn't work". When Bottleship is online, the browser also offers your passkeys on the username box (passkey autofill): pick one and you are signed in without typing a name. It keeps doing so on a page left open. New passkeys ask to be kept on the device or account so this works; passkeys added before still sign in by typing the name first.
- **Ghostship follow-ups from the live check**: a paused or stuck Docker or Podman is reported as "not answering in time" after 20 seconds, not minutes (or never). The rootless Podman steps now make the folder for the file and say that the account's own D-Bus session is needed (`dbus-user-session` on a fresh Debian). The Docker stacks guide gives the user the image runs as (65532), not a command the image can't run. Removing a quadlet stack clears its stopped units' failed state before the files go, so root Podman's permission rule allows it and nothing stays listed as failed.
- **Ghostship finds Podman again after its socket restarts**: the quadlet files now give Ghostship Podman's socket folder instead of the single socket file, which a restart leaves behind (Ghostship showed no containers until it was restarted). On rootful Podman the setup also opens that folder to Ghostship's group each time the socket starts, because Podman makes it root-only. Settings → Hosts says how to change an existing file. Docker is as before.
- **Containers say why they can't be read**: a missing socket, a socket Ghostship may not open, a socket nobody answers on and a socket that answers too slowly are named in plain words with what to do, instead of "Error in the hyper legacy client: client error (Connect)". Ghostship also looks for a socket that was missing when it started again every round.
- **Jellyfin sign-in follow-ups**: an account Bottleship makes in Jellyfin for a member ("Bob Jones" becomes "bob jones" there) is no longer listed as a name clash with that member in the next Jellyfin import; it counts as already here. Pressing **Sign in with Jellyfin** after Jellyfin was disconnected now says on the sign-in page that signing in with Jellyfin is switched off, instead of showing the page again without a word.
- **Uploaded websites are read the way a browser reads them** when looking for what they load from other sites: embeds meant for browsers without scripts wait for a click too, and words typed in a text box or title are left alone.
- **DNS checks ask for more**: a name's IPv6 address, the name it points to, its mail or its text records, not only its IPv4 address, and a check can say what the answer should contain. Uptime Kuma's DNS checks of these kinds are imported too.
- **"Keep it local" and "click to load" read untidy pages right**: a copied stylesheet or script could be refused by the browser when its tag held a `>` or was spread over lines, pictures with commas in their address were missed, and a space before an embed's address broke the page.
- **An IPv6 address needs its brackets**: `http://fd00::5:8080` was read as machine `fd00::5`, port 8080, which is a guess. App connections, tiles and the new-version check now refuse it; write `http://[fd00::5]:8080`.
- **Tables read spreadsheets saved with `;` between the cells**, as Excel does where the decimal sign is a comma, with amounts like `1.234,56`. A number that could mean two things (`1,234`) is refused, not guessed.
- **More of a Homarr board comes over**: countdowns were left out ("there is nothing in it"), and notes lost their italics, strike-through, links and numbered lists.
- **The Hosts item on a dashboard** calls its Online column "State", not "Host".
- **News feeds show a line of each story**, under its title.
- **A host shows its own name**: in a container, Ghostship gave the container's id as the host's name, which the pairing page asks you to check.
- **Page access never leaves a change out unseen**: a very long table was cut off and still said "Saved", and one dashboard that couldn't be changed stopped the ones after it.
- **Security review of what comes from outside**: an app's SVG icon could hide parts from the check on how much there is to draw, and keep a processor core busy or stop Bottleship; "Keep it local" took hours on a stylesheet made to be slow; a table's download could hold a formula where lists are separated by `;`; and removing a member with a space in their name didn't lock their mailbox.
- **Easier to read and to use on a phone**: the chosen filter, choice and mail service have enough contrast, and so do the calendar's days of other months; Settings → Apps, Dashboards and the network's Workloads no longer make the page scroll sideways on a phone, the alerts panel stays on its screen, and a device reached with the keyboard on the network map is brought into view.
- **More in the top bar is gone when nothing is in it**: with room for every page it opened an empty box.
- **The network map zooms smoothly on a trackpad**: a small movement jumped straight to the closest or farthest view. The map can't be dragged out of sight any more either.
- **A dashboard fits a phone again**: its name, buttons and the key to the lights go on two lines instead of past the edge of the screen. A group's heading no longer has an empty band above it there, and the name is whole while editing.
- **The preview of a Caddyfile change works for large files**: past about 2,000 changed lines it showed everything as removed and added again.
- **App tiles show their icons bigger, as Homarr's do**: the name on top and the icon filling the rest, at every tile size. Imported apps are square tiles (one cell on a phone). On dark pages icons have no white plate any more; a logo too dark to be seen there (GitHub's, Radarr's) gets a light copy that keeps its colours. The import's table fits its last column.
- **Usernames with spaces, from Jellyfin**: while Bottleship is connected to Jellyfin, a username may have one space at a time between words ("John Smith"), in the Jellyfin import, Sign in with Jellyfin, the join page and Add user. "John Smith" and "JohnSmith" count as the same name, and sign-in forgives extra spaces. The import tidies doubled or end spaces and lists them before you say yes. Apps that don't take spaces get `john_smith`.
- **Every theme fits the new frame**: Default's light side is a darker grey, its Status icon is always red, and Rainbow Vomit's unicorn is back. Starship is off the theme list until 0.0.5; a site already using it keeps it.
- **Security review fixes**: reports go to Forgejo by themselves only when Forgejo has just said the repository is private; an `@name` in a report's title notifies nobody; one member's report pictures can take up 25 MB at most; only the Admin can set or remove the Mastodon key; and the privacy notice now covers reports and Forgejo.
- **SVG icons and Homepage's `mdi-` symbols** (#512): an app whose own icon is an SVG now gets it, drawn once as a plain PNG; the SVG itself, which can carry scripts, is never kept or shown. A Homepage file's `mdi-…` names (with their colour, if given) become the same symbols, built into Bottleship, so nothing is downloaded for them. See `docs/IMPORT.md`.
- **Internet history chart, like the router's own** (#517): a small Internet panel beside the chart, download and upload lines with the amounts at the left, latency (milliseconds at the right) and packet loss when a Status ping check is set up (an outside host is followed if there is one), a 1h / 1D / 1W / 1M switch, a status strip under it (online, slow or lossy, offline) with its key, and a hover readout with the average and peak of each. Pressing the chart, or the arrow keys on it, shows the map as it was then, for any of the four times.
- **Kill, pause, resume, rename, remove and run a health check** (Portainer-level container management, C5): a container's page offers each only when it makes sense (Stop and Kill for a running one, Resume for a paused one, the health check only where the container has one), and the bulk bar has Kill, Pause and Resume. New allow words `kill`, `pause` (resuming comes with it), `healthcheck` and `rename`; `remove` now covers single containers too. On a quadlet, Kill goes through systemd and rename and remove are refused with a pointer to Stacks; remove needs a stopped container, and only removes its unnamed volumes when ticked (named volumes are always kept). The health check is Podman's own (Docker has no call for it). Only sent to a Ghostship that knows them (`more_actions`); every one goes in Settings → Activity.
- **Containers list extras** (C5): every container card has quick links (Details, Stats, Logs, and Console where the machine allows each). Choose how many show to a page (10, 25, 50, 100) and which facts each card shows (status, CPU and memory, image, ports); the address keeps the choice. The live controls gain a refresh choice (off, 10 s, 30 s, 1 min), kept in your browser.
- **Your own app templates** (C5): beside the built-in templates, **Your templates on this machine**: write one (same form as the built-in ones, with `{{key}}` fill-ins), or use **Save as template** on a stack's page. Saving from a stack leaves the `.env` files out and turns the values it recognises as secrets (secret-sounding names, addresses with a login, block values, Kubernetes `name`/`value` pairs) into password fields, made new each time. It is best effort, so the page asks you to check the files; a Kubernetes Secret file is refused. Templates are kept as files on the machine you choose, never in Bottleship.
- **Copy a stack to another machine** (C5): a stack's page gains **Copy to another machine**. Pick the machine and a name; the files open on that machine's own review page, checked against what it allows, and nothing is written until you write it there. Compose stacks go to Docker machines and quadlet stacks to Podman ones. `.env` files stay behind and recognised secrets are left empty unless both machines allow showing hidden values; a Kubernetes Secret file stops the copy.
- **Images** (C5): with the new allow word `images`, a machine's Images part can download an image (using the machine's own registry logins), search Docker Hub, give an image another name, and download any image as a `.tar` or upload one (up to 8 GiB; the upload asks you to confirm it's you first). A container's Details tab gains **Save as image**. Every one of these is logged.
- **Engine events** (C5): with the new allow word `events`, a machine's storage bar gains **Events**: what happened to its containers, images, volumes and networks in the last hour, then new events every 5 seconds while the page is open (like the logs). Filter by kind, search by action or name. Only each event's time, kind, action, name and image leave the machine.
- **Add volume and Add network** (C5): with the new allow word `storage_create`, a machine's Volumes and Networks parts have a folded form. A volume takes a name, labels and the local driver's options; a folder of the machine is only allowed inside its bind roots (or with `stack_powers`), checked on the machine. A network is bridge, macvlan or ipvlan, with subnet, gateway, address range, internal and labels; macvlan and ipvlan need the interface they sit on. The engines' own networks can't be made or removed.
- **Engine page** (C5): a machine's Containers · Images · Volumes · Networks bar gains **Engine**: whether it is Docker or Podman, its version and API version, the system and kernel, whether it runs rootless, its storage and logging drivers, control groups, data folder, security options, container and image counts, processors and memory, and disk use by images, containers, volumes and build cache. Read only, with the usual `containers` word.
- **Container console** (Portainer-level container management, C5): a running container's page has **Console** where the machine allows the machine-only word `console`. It opens a terminal in the page: a shell (`/bin/sh`, `/bin/bash`, `/bin/ash`) or another command, as a chosen user, or attached to the container's own process. It needs two-step and your password, and only one per admin per container is allowed (at most 4 on a machine). It closes after 15 minutes without typing, or when your sign-in ends. Opening and closing go in Settings → Activity; what is typed or shown is never logged or kept. The terminal is xterm.js 5.5.0 (MIT), served from Bottleship itself; it is the only admin page that needs JavaScript.
- **Add, duplicate, edit and recreate containers** (Portainer-level container management, C5): a machine's Containers tab has **Add container**: image, command, ports, volumes and folders, environment, labels, restart policy, networks, limits, and a separate part for what gives power over the machine (privileged, devices, capabilities). On a Podman machine where Bottleship writes stacks, it becomes a `.container` file shown in Stacks' review, so systemd runs it and it starts again after a restart. Elsewhere, with the new allow word `create`, the engine makes it; anything with power over the machine is listed for a second press and needs `stack_powers`, and folders must be inside the machine's bind roots. A container's Details tab has **Duplicate**, **Edit** and **Recreate** (with or without downloading its image again): Edit and Recreate make it again in its place the way an update does, and put the old one back if the new one doesn't start. Hidden values are never put on the page: they are copied on the machine. Quadlets are changed through their file. Outcomes go in Settings → Activity, with the update alerts if one is put back or broken.
- **Show a hidden value** (Portainer-level container management, C5): where the machine allows the new machine-only word `console`, each hidden environment variable and label on a container's Details tab has **Show**. It asks for your two-factor code or a passkey, shows that one value on a page the browser doesn't keep, and Settings → Activity names the variable, never its value; Bottleship's database never holds it. A protected container's values stay withheld.
- **A container's processes** (Portainer-level container management, C5): with the new allow word `processes`, a running container's Stats tab lists what runs inside it (the engine's `top`), sorted by any column and searched, with command lines hidden like log lines. A stopped one says it has none.
- **The engine's own answer for a container** (Portainer-level container management, C5): a container's new **Inspect** tab shows everything the engine says about it, as a folding tree or as indented text, with secrets hidden by the same rules as Details at every depth (environment lines, labels, commands, health checks, addresses with passwords; a container's `ghostship.hide-env` names too; a protected container's environment and labels withheld). Hidden on the machine and again in Bottleship; an answer too big for one message has its long values and lists shortened, and says so. Needs `inspect`; opening it is logged like Details.
- **Change a running container's restart policy and networks** (Portainer-level container management, C5): with the new allow word `reconfigure`, a container's Details tab sets its restart policy (never, always, unless stopped by hand, only after a failure) and connects it to a network or disconnects it from one, without recreating it. A quadlet's are in its file (Stacks); a container on the machine's network or another container's can't join or leave networks; disconnecting the only network a container has asks first. Logged in Settings → Activity.
- **Pods** (Portainer-level container management, C5, from the Cockpit study): a Podman machine's Containers tab lists its pods, each with its containers under it (the pod's placeholder container is never shown), its ports, and Start, Stop, Restart and Remove as they fit its state. A quadlet pod is started and stopped through systemd and never offered Remove (its `.pod` file is in Stacks); removing a pod first lists the containers that go with it. Needs `pods` and the action's word; logged in Settings → Activity.
- **Thingport shows more** (Homarr parity): its newest models, today's featured model and how much was done in the last year, beside the library numbers. A read's path can now ask by day (`{day:0}`).
- **Pods** (Portainer-level container management, C5, from the Cockpit study): a Podman machine's Containers tab lists its pods, each with its containers under it (the pod's placeholder container is never shown), its ports, and Start, Stop, Restart and Remove as they fit its state. A quadlet pod is started and stopped through systemd and never offered Remove (its `.pod` file is in Stacks); removing a pod first lists the containers that go with it. **Add pod** opens Stacks with a `.pod` file to fill in where Bottleship writes stacks, so the pod starts again with the machine; elsewhere, with the new allow word `create`, Podman makes the pod directly with the ports you give. Needs `pods` and the action's word; logged in Settings → Activity.
- **Archive Team Warrior** (Homarr parity): connect a Warrior's address and App news shows its status, project, items in progress, finished and failed, download speed and broadcast message. A read listens to the Warrior's own websocket for 2.5 seconds, reads at most 1 MB and 256 KB a frame, keeps at most 200 items and goes through the same address check as every other read; plain `http://` only. Homarr's Warrior item imports as that connection.
- **The rest of Homarr's items** (stock price, Minecraft server status, latest releases, Wazuh): four more apps that can be connected and shown in App news. A stock symbol, a Minecraft server's name or a GitHub `owner/repo` is the connection's key and goes into the address (a new built-in-only sign-in, `path`, that refuses anything but plain characters); Wazuh signs in with a Basic-auth request and no body (`basic` on the `login` sign-in). Homarr's items of these kinds import as App news items with their key; Bedrock servers and releases from places other than GitHub are named as not carried over. The stock price comes from Yahoo Finance's public chart address, which isn't an official interface and may change; the game server status from mcsrvstat.us; releases from api.github.com. Each is a connection you add on purpose. The timetable (search.ch's stop board, key = the stop) came with them. Archive Team Warrior came after (below). Not built: Homarr's assistant.
- **Scheduled container jobs** (Portainer-level container management, C4): Settings → Containers → **Scheduled jobs** offers two kinds per machine, and only two: **Remove unused images** (every day or every week) and **Update in the window**, which queues every container with an update available for the machine's update window. Both run inside that machine's update window, once per opening; a machine without one says so, with a link to set it. Each choice is only offered where the machine allows `prune` or `update`. Runs are logged as "Scheduled job"; a failure raises the new alert **A scheduled job failed**. New table `container_jobs` (migration 178). See `docs/GHOSTSHIP.md`, "Scheduled jobs".
- **Stacks: deploy from Git** (Portainer-level container management, C4): a stack in Bottleship's own folder can follow a branch of a Forgejo, Gitea or GitHub repository, either when the Git host's webhook says (`/hooks/stack/{id}`, signed like Git publishing's) or every 5, 15, 60, 360 or 1440 minutes. Bottleship takes only the stack's files directly in the chosen folder (at most 16, from a branch archive of at most 16 MiB), never runs anything from the repository and never builds images; files only on the machine (a template's `.env`, say) stay. The first version waits for **Approve and deploy** on the review page. Later ones deploy on their own and are put back if they don't start, unless they ask for more power than the approved version, fail the checks or can't be converted (compose in Git on a Podman machine is converted on each deploy). Then they wait, and the new alerts **Stack update put back** and **A stack update waits for you** say so. Each check and deploy is logged as the admin who set it up; once they're no longer an admin, nothing deploys on its own. Off with Git in Optional features. New table `stack_git` (migration 177).
- **Stacks: write, deploy, undo and remove quadlet and compose stacks** (Portainer-level container management, C3): a machine's new **Stacks** tab and **Machines → Stacks** list the stacks Ghostship can see, grouped as Bottleship's own, others', pods, compose and loose files, with the account each rootless one runs under. Each stack has a page with its units and, with the new machine-only allow word `stack_read`, its files in full (passwords included, so every look is in Settings → Activity). With `stack_write` and `stack_powers` (both machine only: writing stacks gives Bottleship's admins root on that machine, the same as Portainer, so only turn them on where you'd give them root) an admin can edit a stack or start a new one in Bottleship's own folder, or add one from **Add an app**'s templates; **Review changes** shows each file's changes line by line, what the stack may do (host network, the machine's folders, devices, extra powers), SELinux warnings with **Add :z** and **Add :Z**, and Podman's checks, before **Write and deploy** or **Write only**. Ghostship checks again, keeps the version before for **Undo last change**, reloads systemd through a polkit rule that allows only Bottleship's folder, and puts files back if Podman refuses one. On Docker, compose stacks are deployed by a short-lived, locked-down helper (the official Docker CLI image, pinned by digest; no network, read-only, never builds, never removes volumes). On Podman, **Convert to quadlets** turns a compose project into quadlet files, with notes and refusals shown first. The review still flags what would give a stack power over its machine (privileged containers, devices, the host's network, folders outside the stack's own and the owner's bind roots in `GHOSTSHIP_STACK_BIND_ROOTS`); stack names the machine's own services use (bottleship, caddy, docker, podman, systemd…) and names of other stacks and compose projects are refused; Ghostship checks the files on disk again before running them, and every write and action asks for your two-factor code or a passkey. New settings `GHOSTSHIP_STACKS`, `GHOSTSHIP_COMPOSE_STACKS`, `GHOSTSHIP_STACK_BIND_ROOTS` and `GHOSTSHIP_STACKS_HOST`; new tables `machine_stacks` and `stack_notes`, seat columns on `machines` and the machine's bind roots (migrations 174 to 176). See `docs/GHOSTSHIP.md`, "Stacks".
- **Updates across machines, several containers at once, an update window, and private registries** (Portainer-level container management, C2): **Machines → Updates** lists every container with a newer image waiting on every machine, and why one can't be updated, with **Check now** for each machine. Ghostship uses Podman's own check where there is one (or a small daily timer of its own on Podman 5, never Podman's own auto-update timer) and asks the registry for the rest. Tick containers on the Containers table, a machine's tab or the Updates tab and start, stop, restart or update them together: machines side by side, one container at a time on each, every action in Settings → Activity, and the run goes on if the page is closed. Each machine can have an **update window** (days, start time, hours) and **Update in the window** queues updates for it. With the new allow word `registries`, a machine keeps **registry logins** for private registries, added with the authenticator code; the password stays on the machine, never in Bottleship's database, logs or Activity. New settings `GHOSTSHIP_AUTOUPDATE_FILE`, `GHOSTSHIP_REGISTRY_AUTH` and `GHOSTSHIP_REGISTRY_HOSTS`. New tables `container_updates`, `update_windows` and `queued_updates` (migrations 172 and 173). See `docs/GHOSTSHIP.md`.
- **A page for each container, log search, and images, volumes and networks** (Portainer-level container management, C1): click a container's name anywhere to open its page. **Details** shows its image, command, ports, mounts, networks, environment and labels with secrets hidden (needs the new allow word `inspect`); **Stats** shows live numbers with Pause and graphs over time; **Logs** follows the newest lines, or searches a time window once with the matches marked, and downloads the same choice as a text file with secrets hidden. Open in Dozzle (from the same time) and Open in Grafana (a link template in Settings → Containers) when those apps are set up. A machine's Containers tab now starts with **Containers · Images · Volumes · Networks**: disk use, what each thing is used by, and why Ghostship keeps something (in use, named in a quadlet file, part of a compose stack, protected, built in). With `prune`, unused images and networks can be removed, all at once or one by one; removing unused volumes needs `prune_volumes`, which only the machine itself can allow, and the machine's name typed. Every look at details or logs, every download and every removal goes in Settings → Activity. The old logs page's address opens the Logs tab. See `docs/GHOSTSHIP.md`.
- **Unique visitors** (Stage 5 B): the Visitors page shows one estimate a day of how many different people came, usually within 2%. Only the day's number is kept: no list of visitors, no address and no code, and the key that makes the codes lives only in memory and changes at midnight, so nobody is followed from one day to the next and days can't be added up. A day with part of it not counted (a restart, or the Visit counts switch changed) says "partial"; a small day says "fewer than 5"; today's number is saved at midnight. New table `visits_unique` (migration 162), deleted after 13 months like the other visit totals.
- **Apps under a home-only address get their Caddy block** (#530): when Bottleship's own address is a home name (`bottleship.home`, `.lan`, `.internal`), the apps under such names were skipped when Bottleship wrote its Caddy blocks; they now get theirs. A home-only name is still never offered for publishing (Cloudflare). Hosted websites and other sites' domains still need public names.
- **An app's own icon, from its address** (#512): when the icon library has none, Bottleship asks the app itself for its favicon (it reads the app's home page for the icon it names, or tries `/favicon.ico`), on import and in the icon picker's new **Icon of an app or site** box. Only that one address is asked, so apps on your home network work too. A PNG, WebP, JPEG or an `.ico` with PNG pictures inside, up to 256 KB, is kept as a copy; a GIF or an old bitmap `.ico` is not. The picker says "app or site", never "website". See `docs/IMPORT.md`.
- **Devices say what they are, and what their SSH says** (adapted from Scanopy, see `THIRD-PARTY-NOTICES.md`): a device's page shows **Says it is** (printer, scanner, Chromecast or Google Cast, AirPlay, speaker, HomeKit, Philips Hue, Home Assistant, Matter, ESPHome, computer, Apple device, file sharing, screen sharing, SSH), found over multicast DNS by a Ghostship that sweeps, with only a fixed list of words kept and never text of the device's own. On My diagram a device nobody gave a type to is drawn as a printer, TV, storage or computer from it. **SSH says it runs** shows the one line an SSH server sends first, named by Rapid7 Recog's fingerprints (BSD-2-Clause; for example OpenSSH 8.2p1 on Ubuntu Linux 20.04), or the line as it is when Recog doesn't know it. New column `network_ports.greeting` (migration 164). See `docs/NETWORK.md`.
- **Ghostship's container engine, groundwork** (Portainer-level container management, C1 and C5): a new library inside Ghostship (`ghostship/engine`) reads and changes a machine's containers through the Docker or Podman API and, for quadlets, through systemd. Ghostship can now answer a container's details (secrets hidden before anything leaves the machine), live numbers for one container, a storage list with safe removal, a range of logs and pods. Allow words now fit up to 64 (migration 167).
- **Install guide: `catatonit` with Podman**: rootless Podman needs it to start apps grouped in a pod; the install step now installs it. See `docs/INSTALL.md`.
- **Machine pages wait for pairing** (2026-12-12): Machines, Containers and the Security menu items, their settings links and search results, and the dashboard's machine items stay out of sight until a Ghostship is paired (Containers until a paired machine allows containers, Security until one allows Suricata). The greyed menu items are gone. Settings → Machines shows a "Manage your machines and containers" card while nothing is paired, and Overview shows it once with "Not now". An old bookmark to a hidden page says how to pair. Removing the last paired machine says the pages are hidden and nothing was deleted. Bottleship now keeps each Ghostship's feature words, so a machine with an older Ghostship says "Update Ghostship on this machine to use ..." instead of offering a button that would fail. New column `machines.features` and table `ghostship_card_hidden` (migrations 165 and 166).
- **Network map shows traffic from the start** (#517): the "Show internet traffic" switch is on the first time you open the page (it remembers your choice after that), so the amounts on the links are there without finding the switch.
- **Internet history is a chart** (#517): the network page shows download and upload as two lines over 1 hour, a day, a week or a month (a week or a month averaged, with each point's peak), with the amounts at the left and a readout of the nearest reading when you hover; the up and down status bar stays under it.
- **Network map shows how much each link carries** (#517): with the traffic switch on, a busy cable gets its amount written on it in a size that stays readable however far the map is zoomed out, and hovering a link gives both rates and its share of the line to the world.
- **Network page uses the whole window** (#517): on a wide window the Map tab is two columns, the summary, tabs and filters in a narrow column on the left and the map filling the rest as tall as the window, like the router's own page; a narrower window keeps one column. The history bar's long "good" runs use the quieter blue and the Internet square the new accent.
- **Network page, easier to read** (#517): the map opens with names you can read (about 10 px or more) instead of shrinking a wide network until the names are tiny; drag to see the rest, and the Fit button still shows everything (a phone keeps the whole map to pinch into). A router, switch or access point that no source lists itself now counts as online when a device behind it was seen, so "Gear online" no longer says 0 of 5 beside twelve devices online.
- **Download my data includes your reports** (#518): the file now has the reports you sent (text, state, times, pictures by size) and the answers to them, never the team's notes or anyone else's reports.
- **Machines looks** (#519): on a machine's Overview, the Cyberpunk theme draws the processor ring as the large centre dial with the other three around it (plain rings on a narrow screen).
- **Tables on pages, safer** (#523): a table's line or tag shows nothing while the plugin it came from is switched off, as the plain block already did; and a page full of script tags is read quickly.
- **Root Podman steps** (#520): the setup steps make the polkit rules folder first, so they work on a machine that has none yet.
- **The visitor map's globe is drawn by cobe** (#517): Admin, Map shows a globe you can drag or turn with the arrow keys, with a dot for each country that had five or more visits (bigger dot, more visits), and a Globe or Flat map button. It uses cobe 2.2.0 (MIT), kept inside Bottleship and loaded from it, nothing from the internet. Countries with fewer than 5 visits are not on the globe and say "fewer than 5" in the table. Without a script or WebGL the page is the flat map and the table, as before. The "Turn the globe to" links are gone.
- **Status checks like Uptime Kuma, the last parts** (#521): Add a check opens on Web page; a web page check's address can be changed from its Edit page and its history, alerts, group and tags come with it; the guide describes every part (the form, Test, pause, edit, clone, delete, tick boxes, groups and tags, maintenance times, the pulse line, incidents, the import).
- **Before joining, steps for each app, and a start page** (Wizarr and Organizr): Users → Invites → Welcome guide has a "Before joining" box: a short text about the server, and rules that a new member agrees to with one tick (kept with the version of the rules; changing the rules asks only new members). Each welcome step can be shown to everyone or only to members whose invite gave them one app, and the progress line counts only a member's own steps. People choose a start page (a dashboard or an app they may open) on their Account page, and an admin can set one per group (Users → Groups); it is where they land after signing in or joining when no other address was asked for. A choice they can't open is skipped, and Home stays one click away. New tables `join_rules`, `join_agreements` and `start_pages`, and a column on `welcome_steps` (migrations 154 to 156).
- **Privacy notice, round 2**: Visit counts are a switch in Settings, General (off on a new install; an install that already counted keeps counting). Members are asked **Yes** or **No thanks** before their page views count, on the privacy page and their account page, and every page has a **Privacy** link at the bottom. Each sign-in to an account now keeps its address, device and way in for 30 days and its country for 365 (admins can shorten both, never lengthen), shown on **Your devices and places**. The notice lists what other apps on the server keep, added by itself when an app is found or connected; an admin can add "Members don't use this" with a reason but cannot remove the sentences. New tables `privacy_choices`, `member_places`, `privacy_app_marks` and the switch (migrations 154 to 157).
- **App news on the board**: the board's Add widget picker now offers App news, which shows what any connected app says about itself (all 67 apps, up to six to an item). Pick it, tick the apps, and it appears in place; the "Works with" filter and the "Needs a connection" marker now cover every app. Homarr's general items (stats, graphs, health, UPS, firewall and the rest) import as one App news item holding the connected apps.
- **Eight more apps**: PeaNUT (UPS), llama.cpp, OPNsense, pfSense, Tdarr, PatchMon, Thingport and Umami can be connected and shown on a board, and Homarr items for them (and for Home Assistant, Immich and the DNS blocker's controls) come across as each connected app's news. Homarr items Bottleship has no widget for are no longer turned into note cards: the import lists them as not carried over.
- **Widget picker says what needs a connection**: a widget that reads an app none of whose kinds is connected yet shows "Needs a connection" under its name.
- **Make your own (custom API)**: Settings → Integrations → Make your own turns a form (name, how the key is sent, the path to ask, where a list is, up to six values with their paths) into a normal integration for any app that answers with JSON. It goes through the same review as an uploaded file, uses an app connection for the address and key, and can't post, set headers or name a host. New table `custom_integrations` (migration 151).
- **Dashboard tiles**: an app's picture that can't be loaded (its icon was taken away) shows the app's letter instead of a broken-image box; pictures on dark themes sit on a soft light plate so dark marks (GitHub's) can be seen; a short card shows only whole lines; the weather's first line carries the sky icon; the widget picker can filter by service; Homarr's general stats items import as each connected app's news.
- **Finer board grid** (dashboard overhaul): a new board's Base layout has 20 columns (was 10), so a card can be sized in half steps; a kind's usual size doubles to match, so cards look the same. Existing boards keep their columns (Settings → the board → columns changes them). In edit mode the empty cells are now faint outlines that show a plus on hover; dragging across cells still sizes a new widget.
- **Reports inbox** (#518, part 3): lists for Open, Mine, Waiting, Finished and All with counts, a search (title, text, sender, number; `%` and `_` are plain letters), urgent and New first, a count of reports assigned to you on the menu, a question before a report is deleted, and "Delete finished reports after" (never to start, 90 days or 1 year).
- **Tables on pages** (#523): show a table as a list, cards, a calendar or a chart with `{{block events calendar}}` on a simple page or one `<bottleship-block>` tag in an own HTML page (only tables open to everyone). Each table has copy-ready lines, the AI rule sheet explains the tag, and Events, Goals and Opening hours can be made ready-made.
- **Pictures on reports** (#518, part 6): add up to three pictures to a report. They are drawn again when saved so hidden details are removed, shown only to the sender and admins, never sent out, and deleted with the report.
- **Reports to Forgejo** (#518, part 5): connect a Forgejo repository under Settings → Reports (the Admin only, with two-factor), and send a report as an issue after a preview. Closing the issue closes the report and the other way round. Automatic sending is off by default and refused for a public repository.
- **Reports by email** (#518, part 4): new reports and answers are emailed to admins with a confirmed address, and members can choose email about their own reports. Mail that can't go out is tried again for a day. Settings → Reports has the two switches.
- **Building a dashboard happens on the dashboard.** Press any empty square, or drag across several,
  and choose what goes there: you see it in place before you add it. A card's settings open beside
  it and it changes as you type, every change can be undone until you save, and apps and links are
  added the same way. On a phone: hold a card to drag it, tap it for its settings. Boards now have
  the whole width, with the menu as icons.
- **Machines shows cards** (#519, parts 1 to 3): a card for each machine with rings for processor,
  memory, disk and heat, a strip for when it was busy, what needs attention, and every container as
  a tile. A machine that went quiet is dimmed with its last-heard time, never shown with old
  numbers as if live. The table is still there as **List**. A new **Usage** page shows one machine's
  numbers and graphs in folding groups, with one marker across all graphs.
- **One machine has tabs** (#519, parts 4 to 6): Overview, Containers, Services, Drives, Usage,
  Network and Alerts, each a real link that works without a script. Drives get a verdict in words
  (Healthy, Watch this drive, Failing, Not known) with bad sectors and how many are new this week.
  Usage can show three months from the daily summaries. An empty tab says what is missing and how
  to turn it on. The Machines pages refresh their numbers every 10 seconds, with Pause, and stop
  after ten minutes with nothing touched.
- **Found apps: Scan now and Add now** (#522): the Found list has a Scan now button with when the machines last
  sent their containers, and apps that need no key (like Pi-hole) are added in one click. Apps that need a key
  still open the form.
- **Setup steps for every way of running apps** (#520): the pairing page now asks "How do your apps run?" with
  a way to find out, and has steps for Podman as root (a user of its own, a narrow permission to restart quadlet
  services, and a ready quadlet file), Podman as your own user, and Docker. Quadlet folders are now read, so
  stopped quadlet apps still show.
- **Containers can be a table** (#519/#520): on the all-machines Containers tab, choose Table for one row each
  (container, machine, state with health, image, processor) with columns you can sort; on a phone each row
  becomes a small card. Tiles stay the default.
- **The status page lists previous incidents** (#521): under the checks, each stretch a listed check was down
  in the last 7 days, newest first, with how long (or "still down"). Names only, never addresses.
- **Graphs can be zoomed** (#519): on a machine's Usage tab and on the Usage page, drag across any
  graph to zoom every graph in to that stretch, or pick a From and To by hand (up to a week back, at
  least five minutes). It works without a script through the form. The marker across all graphs now
  also shows on the Usage tab.
- **Machines looks across all machines** (#519, task 7): the Machines page has Machines, Containers and
  Usage. Containers shows every container on every machine with search and filters that work without
  a script. Usage shows the busiest containers (by processor, memory or network, for a day, a week or
  three months), the busiest time of day and which disks are filling up.
- **Map page** (#517, part 1): Admin → Map shows visitors by country on the world map that ships inside Bottleship, with a table of every number. It uses the Visitors page's own totals, so nothing new is kept and nothing is sent anywhere.
- **My diagram on the Network page**: arrange your devices by hand on a canvas, choose how each is
  drawn, and see each one's state live. Drag, use the arrow keys, or type positions. See
  `docs/NETWORK.md`.
- **Visitors page looks like a modern analytics page**: number boxes with up or down against the period before, a bar graph, panels for pages, sources, countries and devices, and click any name to narrow the graph and numbers to it (one filter at a time: Bottleship still never keeps who did what together).
- **App connections finds your apps** (#522): the apps running on your connected machines are listed at the top, with Add (fills the form in) and Hide. Nothing is added or sent without you; manual adding stays.
- **General settings redesigned** (#524, parts 1 and 2): every setting is out in the open with its switch or box beside it, one Save for the page (a bar shows when something isn't saved), no more Change links on this page. Saving writes and logs only what changed.
- **Reports are a conversation** (#518, parts 1 to 3 in part): members open each of their reports, read the replies and answer back; new states (working on it, needs an answer, won't be done); a question kind; admins can add team notes members never see, hand a report to an admin, and mark it urgent. The button says **Report a problem** everywhere.
- **Tables get more** (#523): fields that are a choice from a list, long text, and "must be filled in"; search, sort and filter on a table's rows; and spreadsheets: download any table as CSV, or add rows from a CSV file (all or nothing; a value that looks like a formula is made safe on the way out).
- **Users table: search, sort, pages and a Registered column** (from Organizr's Manage Users). Find people by name or email address, click a heading to sort, choose how many to a page. Works without a script.
- **Welcome guide for new members** (from Wizarr's wizard): an admin writes up to 20 steps (Users, Invites, Edit the welcome guide), and a person who joins with an invite sees them one page at a time, with Back, Next, Skip and an optional button to an app. Works without a script.
- **The network map is drawn like UniFi's topology** (f167): the internet at the top, then the router,
  switches and access points, each device under the one it connects through. Drag, zoom, fold a
  branch. The old list is still under it and is all you see with JavaScript off.
- **Show internet traffic**: how much each device uses, not only which one. Each link is two lanes
  (download blue, upload violet) that grow thicker and move faster with use, with the numbers in
  words, a card for the internet's own rate, and a "Who is using the internet" ranking that lights up
  the path to a device. Updates every five seconds from a UniFi OS console.
- **Network history** (off until you choose days, Settings → Network): a last-24-hours bar under the
  map marks when devices went away or came back; press it to see the map as it was. It stays on your
  server, with a button to forget it all.
- **One command sets everything up** (#513): Bottleship, Caddy and Ghostship, connected to each other,
  on Debian or Ubuntu with Podman or Docker. It shows every change and asks first, puts everything
  back if something fails, and can take it all out again. See `docs/INSTALL.md`.
- **The Proxy page says why it can't reach Caddy** (#513), and says so when a site in your Caddyfile
  already has Bottleship's address. Connecting through Caddy's control file works with Caddy 2.8 too.
- **Bottleship can edit your Caddyfile** (#515), once the file lets it (the setup command does that): add,
  change and remove sites, edit it as text, reformat and organize it. You see each change first, Caddy checks
  it, and you can go back. See `docs/CADDY.md`.
- **Sites already in your Caddy are added by themselves** (#515), for admins only until you choose
  who may open each one.
- **High-risk changes ask for a two-factor code or a passkey every time** (#514), such as going
  online, downloading a backup, installing a plugin or making a Co-Admin.
- **The What's new window closes and stays closed.** After Got it or Esc it came back as a box on the
  page until a reload. It is also bigger, so on a computer its notes fit without scrolling.
- **The Dark Reader extension leaves Bottleship alone.** It turned QR codes dark grey on black so no
  phone could scan them, hid Gothic's painting and made words hard to read. Bottleship has its own
  dark looks, under Settings → Look.
- **An Import page** (#481): Settings → Server → Import brings apps and tabs over from Organizr,
  Homepage or Homarr. Organizr's tabs now go to the menu unless you choose a dashboard. The Users
  page gets the Jellyfin and Plex import buttons.
- **A shorter Users page** (#504): one line a person, Save only on a row you changed, and Email
  address, time limit and Delete in a menu.
- **Importing people asks first.** It shows how many people it would add (and skip, or sign out)
  and waits for your yes, then shows a progress bar.
- **Gothic has a new woodland**, painted in layers: the fog and the flying bats go behind the near
  trees, the moon stays clear of the menu, and the torn edges are quieter. Wraith, a blue colour
  set, replaces Candlelight; anyone using Candlelight goes back to the site's colours.
- **Screen readers hear how it went.** After a form is sent, they start at what needs fixing or at
  the Done message; before, only the page's title was read (#432).
- **Rainbow Vomit's unicorn, Gothic's bats and Punk's ransom-note headings show in Safari**, which
  ran the page's script before the theme's styles had loaded.

### Changed

- **Ghostship's file for rootless Podman now has `SecurityLabelDisable=true`.** On machines with
  SELinux (Fedora, RHEL, Rocky, Alma…) Ghostship couldn't start as given: SELinux kept it from Podman's
  socket and from writing its stacks folder ("can't write (check its owner)" or "Socket not found").
  Ghostship drives your account's Podman, which can already do anything your account can, so SELinux's
  confinement held nothing back there; Portainer is run the same way. Where SELinux is off the line
  changes nothing. If you set Ghostship up with Podman before, add the line under `User=%U:%G` in
  `~/.config/containers/systemd/ghostship.container`, then `systemctl --user daemon-reload` and
  `systemctl --user restart ghostship`. Tried on Fedora 45 (Podman 6.1, SELinux enforcing).
- **Bottleship's own web address may be a home name** (`bottleship.home`, `.lan`, `.internal` and so
  on) on Settings → Proxy. It is saved with a warning instead of being refused, for homes that serve
  it with Caddy's own certificates and only their own DNS (Pi-hole). Websites still need public
  names; the app blocks Bottleship writes for Caddy now follow the same rule as the address (#530).

### Fixed

- **Rainbow Vomit's top bar sparkles** instead of looking like TV static: real four-pointed sparkles,
  some of them twinkling. Its buttons, menu and count badges no longer have specks over their words.

## 0.0.3 (2026-12-09)

### Security

From a security review of 0.0.2 (2026-12-08). **Start 0.0.3 with a fresh data folder**: there is no
upgrade from 0.0.2 data for this release. If you ever forwarded port 8585 on your router, close it
first.

- **A setup code for new installs.** A fresh Bottleship prints a one-time code in its log, and the
  setup page and the first-run restore ask for it, so nobody who can reach the port can claim the
  Admin account. Lost it? `bottleship setup-code`.
- **Never forward port 8585.** A warning on the setup page, in the log and in the install, quadlet
  and FAQ pages, and a notice on the overview when every visitor seems to come from the container's
  gateway address (the Podman 4 default), with the fix (`Network=pasta`, or Podman 5).
- **Nobody can lock an admin out of signing in** (#498). Admins with two-factor are no longer
  stopped by someone else's wrong passwords; passkeys and sign-ins from home skip the account's
  limit. Wrong two-factor codes have their own count: two free, then a wait that doubles with each
  miss, up to an hour, and the third miss emails the owner that their password may be known. A new
  **Strict account limits** switch (Settings → Proxy, Home network tab) makes home count like
  anywhere else, for setups where "home" can't be trusted. On the server, `bottleship unblock` and
  `reset-password` always get an admin back in.
- **Home-screen icons are stricter** (#499): a file named like an icon (`icon-final.png`) no longer
  opens without sign-in, and each app has a switch to turn the icon exception off.
- **serde_json 1.0.157** for three known flaws (#490), in Bottleship and Ghostship.

### What's new

- **Ping checks** on Status, beside TCP and DNS: **Add a check → A machine (ping)**, for a switch, a
  printer or a camera with nothing else to ask. It is up when the machine answers a ping. Bottleship
  uses Linux's ping socket for programs that aren't root, so the container needs no extra rights.
  Docker allows it as it is. **Podman needs one new line** in `bottleship.container`:
  `Sysctl="net.ipv4.ping_group_range=65532 65532"` (in the install guide now). Ubuntu 24.04 also
  needs a one-time setting on the computer itself (in the uptime guide). Where pings aren't
  allowed, the form says so.
- **The Uptime Kuma import brings ping checks over** as ping checks, instead of leaving them out.
- **What's new after an update** (#491). The first time each person opens Bottleship after an
  update, a short "What's new in version 0.0.3" window says what changed; **Got it** (or Esc) closes
  it until the next version. Admins and Co-Admins also see a **For admins** part. Someone who
  skipped versions sees up to three at once. **What's new** in the account menu shows every
  version's notes. It can be switched off for everyone in Settings → General, and by each person on
  their account page. Never shown on the sign-in, invite or setup pages, or on hosted sites. Without
  scripts it is a box at the top of the page.

### Themes

- **Default has a light side again** (#478): light grey, never white, for anyone who picks light or
  whose device is set to light. Dark stays as it was. App and menu colours are made darker on the
  grey where they need it, and Default gets the light/dark button like other two-sided themes.
- **Pirate, redone** (#478): a black-sailed ship under the moon, its flag and skulls, pages on an old
  sea chart, and a Captain's cabin colour set with the cabin's plank wall instead of open sea.
- **Gothic is a moonlit woodland**, painted for Bottleship: fog rolls along the ground, eyes
  open in the dark now and then, bats hanging in the branches fly a loop and come back when the
  pointer comes near, and a colony and a lone bat cross the sky. The moon shows tonight's real
  phase on the painted moon, and a faint veil behind the page keeps words readable. Each colour set
  turns the painting to its own colour. The castles, rose window and crow are gone.
- **Rainbow Vomit** (#478): new butterflies, in clouds at different depths, a new mirror ball, and a
  unicorn in the corner: poke it (or use the keyboard) and it turns queasy; poke it again and it throws
  up a rainbow in the colour set's colours. It never covers the page.
- **Punk** (#478): a flyer wall with circle-As sprayed, stencilled and stuck on, torn flyers, and page
  headings cut out like ransom notes (screen readers still read plain words).
- **Pride** (#478): dancers, a DJ, a march and a town.
- **Autistic Pride, redrawn** (#478): a cosy, quiet room under a neon infinity sign. Only the lamp's
  glow moves, slowly, and not at all with less motion.
- **App names fit their cards** in every theme.
- Gothic's woodland and Rainbow Vomit's unicorn were made by the project's owner. The other new
  pictures are public domain art. All are credited in `THIRD-PARTY-NOTICES.md`.

## 0.0.2 (2026-12-06)

The next alpha. Its theme is Ghostship at parity with Beszel and Scrutiny, together with the import
and icon work that was waiting for the next alpha.

### Ghostship

- **More readings**: swap, network and disk speed, use per container, each processor core, fans and
  batteries.
- **Busy alerts**: processor, memory, load and network, held for 10 minutes so a spike doesn't page you.
- **Alert limits for each machine**: warning and critical levels for disk, temperature, processor,
  memory, load and network; the standard limits when you set none.
- **Alerts for batteries running down**, storage pools and RAID arrays that aren't healthy, and
  network checks that keep failing.
- **Storage pools**: ZFS, btrfs and Linux RAID, read as files with nothing run.
- **Network checks from the machine** (`GHOSTSHIP_CHECKS`: port, web address, DNS), a heartbeat for an
  outside monitor and the count of waiting package updates, all set on the machine itself.
- **Limits** can be set for every machine at once, with the minutes a reading is held.
- **Graphs** for load, temperature, each disk and the busiest containers, over 1 hour, 6 hours, 24
  hours or 7 days.
- **Drive health** that leaves sleeping drives asleep, and eMMC wear.
- **Guides** for Unraid and TrueNAS SCALE (untested on those systems), and for showing a stand-in
  page when a whole machine is down.
- **A machines table** with disk, temperature, load and version, search, filter and sort, and a mark
  on any figure over its limit.

**Not built yet:** ping and certificate-expiry checks, fan alerts, hardware RAID cards, and Unraid's own
array state. The Unraid, TrueNAS SCALE and take-over guides have not been tried on real systems, and
the ARM image is untested until the dev Pi is available.

### What's new

- **Visitors' real addresses behind a Cloudflare tunnel** (#421). Through a tunnel, every visitor
  used to arrive as `cloudflared`'s one address, so one person's wrong passwords locked out everyone
  and "signed in from somewhere new" was blind. Settings → Proxy now notices the tunnel's address
  and offers to use Cloudflare's `CF-Connecting-IP` for visits from that address only. Anyone else
  sending the same line keeps the address Caddy sees, and tunnel visits still never count as at
  home. For your own Caddy blocks: `import bottleship_tunnel` and `{bottleship_visitor}`.
- **Cyberpunk boxes and buttons match the Night design**: the same four-step pixel corners, a
  stepped outline on cards, boxes and ghost buttons (brighter on hover), the violet gradient button in
  semibold, and no neon line under the top bar. The circuit-board background is unchanged.
- **Cyberpunk's circuit board is toned like the Night design**: the board's lines are fainter,
  the chips are drawn in the same lavender as the lines instead of bright violet, and the glows and the
  running lights along the foot are softer. The art is unchanged, and every colour set follows in its own colours.
- **Cyberpunk's circuit board can be set on the Look page**: how strongly the board lines, chips, glows
  and running lights show, and the chips' colour. The starting numbers are the site's own board, and
  Undo puts the last ones back like any other look choice.
- **Icons when you import apps** (#406): each app from a Homepage, Organizr or list import is matched
  to the icon library by its icon name or its own name, and the table shows the matched icon beside
  a box, ticked by default, to use it. An app's icon settings also take **a picture from a web
  address** (https, PNG or WebP, 256 KB or less, from the internet only), next to search and
  upload. Both follow the "download app icons" switch in General.
- **The import table fits** (#405): on a wide screen it shows every column instead of cutting the
  last ones off.
- **Install and update with `:latest`**: the Bottleship and Ghostship images are published with a
  `latest` tag next to their version tag, and the install guide pulls `latest`.
- **Every page can show your own HTML** (#464). Paste HTML, or upload one file or a zip, in a page's
  editor; it is shown inside the site's menu or full screen, always walled off from Bottleship
  (sandboxed: it can't see who is looking or change anything), with numbered versions and going
  back like subdomains.
- **Files from other sites are blocked unless you allow them** (#464), on pages and subdomains, so
  visitors aren't tracked by companies they never chose. The editor lists what was blocked; allow
  one site at a time after a warning (a stronger one for known trackers), or press **Keep it
  local** to download those files once and keep them with your page. Videos and maps from an
  allowed site wait until the visitor clicks. Subdomains already up keep the sites they used, and
  admins get a notification. The Privacy template lists the sites you allowed by itself
  (`{{outside services}}`).
- **Help for making a page with AI** (#464): **Make this with AI** and **Fix this with AI** give you
  a prompt to copy into any AI (Bottleship never contacts one), a downloaded version carries the
  rules as `AGENTS.md` for coding assistants, the guide is [Making a page with AI](docs/AI-PAGES.md),
  and `/theme.css` gives a page your site's colours and fonts.
- **Ready-made Homes** (#461): the **Sign in** and **Welcome** page templates. Sign in shows
  pictures from the Jellyfin or Plex libraries you tick on Settings → Homepage (fetched once a
  day, served by Bottleship) behind Bottleship's own sign-in box; Welcome holds your site's
  name, what you write about it, your sign-in message and the pages open to everyone. Any page
  can ask for the sign-in box with `<bottleship-sign-in>`.

### Changed

- **Boarding Pass** (#428): the invite that also makes a new member's accounts in apps, and a
  member asking for an app, now have a name. The invite form, the joining page, "Your apps" on the
  account page and Settings → App access say Boarding Pass; the Invites and App access pages keep
  their names.
- **No plugin library address by default** (#427): Bottleship no longer has a built-in address for
  an online plugin library, so it can never contact one unless `BOTTLESHIP_LIBRARY_URL` is set.
  Plugins come with the image (#426); the testers' guide no longer asks for a library address.
- **Gothic: the real moon, in tonight's phase.** The moon is brighter and looks like the real
  one, with its dark seas and bright craters where they are, and shows the moon's real phase each
  night (a crescent when it is a crescent, full when it is full; as seen from the northern half of
  the world). Its glow fades towards new moon.
- **Gothic: the bats are entirely black**, with no light outline.
- **Cyberpunk works in Firefox and LibreWolf.** Its boxes and secondary buttons were painted
  solid purple over their words there (their stepped outline used a Chrome-only feature); the
  outline is now drawn in a way every browser supports. Ultraviolet's menu is a bluer violet, not
  plum.
- **Your own Home is a page** (#464). Home picks a page for each kind of person, and any page can
  show your own HTML full screen, so the separate upload on Settings → Homepage is gone. A Home
  uploaded before moves over by itself as a page called Home, with its versions and the sites it
  used, and the Homepage screen picks it where it picked your own Home.

- **One set of names: Site, Page and Subdomain.** A site is everything at one domain, a page is
  anything read at the site's address, and a subdomain is an app or uploaded HTML on its own
  address. Screens and guides no longer call uploads "websites"; the README has a short Names
  section, and a test keeps the old word from coming back.
- **No Google in what visitors load.** The Email page lists your own server, Proton, Fastmail
  and Zoho first, then iCloud, Outlook and Gmail (sending through Gmail is your choice, and only
  Bottleship's server talks to it). The guides no longer suggest Google as a sign-in
  service, and the roadmap page uses the system's own fonts instead of Google Fonts. A check in CI
  keeps Google fonts, analytics and reCAPTCHA out.
- **The Mail guide explains Proton Mail Bridge's certificate** (#425): choose "Trust this server's own
  certificate", compare the fingerprint Bottleship shows with Bridge's, and what to do if Bridge's
  certificate changes. The option itself is unchanged; it hasn't been tried with Bridge itself yet.
- **Adding a machine is two steps: name it, start the file Bottleship shows.** The pairing code
  is in the quadlet file and the `docker run` command (`GHOSTSHIP_PAIR_CODE`), and Ghostship pairs
  itself on its first start; a restart never pairs again. A refused code is said once in
  Ghostship's log and not sent again. The authenticator QR code isn't part of setup any more:
  `ghostship qr` shows it when you want Bottleship to change what a machine allows (#444,
  options A and B).
- **"Forgot your password?" is counted per account as well as per address**: 5 tries in 15 minutes
  for the same account from one address, and 20 from one address in all. One person's tries no
  longer stop everyone sharing the address (#415, option 3).
- **A server setting for two-factor at home** (`BOTTLESHIP_SECOND_STEP=not-at-home`): from the home
  network, while Bottleship isn't online, an admin signed in with a password alone may use the pages
  that need two-factor. Environment only, ignored once online, logged and shown in Settings. See
  `docs/HARDENING.md` (#412).
- **Caddy sends safety rules with Bottleship's own pages** (HSTS for a year, Permissions-Policy, and
  same-origin opener and resource policies), on by default, with an Off switch on the Proxy page's
  More tab. Not on hosted websites or apps (#417).
- **Real pictures of every theme** (#469): the Look page shows a screenshot of Bottleship in each
  built-in theme and colour set (light and dark where there are both), and the theme in use large
  at the top. `scripts/theme-previews.sh` takes them again; a test fails when one is missing.
- **Report a problem** (#468): everyone signed in can send the admins a problem or a request
  (**Report to Admin**); admins read, reply and close them under **Settings → Reports**, and replies
  reach the person's Alerts and account page. **Report to Dev** opens the project's public tracker
  with only Bottleship's version filled in; admins choose who sees it. The "Something went wrong"
  page offers Report to Admin instead of pointing members at the server's log.
- **Notifications are called Alerts everywhere**, in the menu, pages and guides (`docs/ALERTS.md`),
  and the page moved to `/alerts` (the old address sends bookmarks on). What Suricata flags is now a
  **security alert**, so the two stay apart (#467).
- **Clearer words** (#467): the gate's messages say where to add an address, the members' menu is
  "Apps and pages", Settings has one name, two-factor has one name and short notices, form errors
  say how to fix them, raw server errors are labelled with a sentence on what to check, and long
  explanations on settings pages are folded under "How this works".
- **One Plain theme instead of eight**: Slate, Meadow, Blossom, Lavender, Ember, Tide, Sunshine
  and Cherry are now the colour sets of a single **Plain** theme, each still light or dark as each
  person likes. A site using one of them moves to Plain with that set by itself, so its colours
  don't change. The Themes page drops from 20 themes to 13 (#470).
- **The plugin library comes inside Bottleship** (#426): **Settings → Plugins → See the library**
  lists the plugins built into this version, and Bottleship never contacts another server for
  them. A plugin still does nothing until you get it and agree to what it asks for. The signed
  online library (either of two keys, #427) stays in the code, switched off.
- **The Themes page shows every theme as a full-width bar** with a small picture in its own colours,
  its own Apply button and Details for its colour sets. Themes keep their place whichever is in use,
  and the pictures don't change with the theme in use (#442).
- **Apps every board can show are now on the Dashboards settings page**, under "App integrations": the list,
  then the form to add or change one. There was a settings page of its own for them; there is one page for
  dashboards now. The "Board apps" menu item is gone, and the old address sends you to the new place.
- **Vibrant accent colours on the Look page.** The ready-made colours were pastel (on dark pages) or muddy
  (on light ones) and hard to tell apart. They are now full-strength and clearly different from each
  other, and still reach the 4.5 to 1 contrast the page needs. "Olive" is now "Lime", since the colour
  is no longer olive. Brown and Grey are unchanged.
- **Gothic's bats** cross the sky as a loose swarm, all heading left, each beating its wings in its own time. A
  small bat crosses the moon, and three bats roost under the crow's branch: when the pointer comes near,
  two take off, circle and come back, while the third sleeps on. With less motion, nothing moves.

### Fixed

- **Settings → Look fits a phone screen in Safari**: the theme cards were wider than an
  iPhone's screen.
- **Screen readers** no longer hear "{}" on each passkey's Remove button.
- **Code plugins run on Wasmtime 50.0.4** (#474): 14 security advisories against Wasmtime 49.0.7,
  published on 2026-12-04, are fixed. They let a plugin crash or stall Bottleship, or corrupt its
  memory, in rare cases.
- **Forgot-password blocks can be lifted**: when too many "Forgot your password?" tries stopped an
  address, the blocked list, its unblock button and `bottleship unblock all` now include it. Before,
  only the 15-minute wait could end it.

### Known limits

- **The security has not been independently reviewed yet.**
- Images are for x86 only, so a Raspberry Pi can't use them.
- People sharing one address are stopped together after five wrong tries. Behind a Cloudflare
  tunnel, turn on real visitor addresses (Settings → Proxy), or this covers every visitor.
- "Home network only" has been tried from one phone network, direct and through a Cloudflare
  tunnel. Other networks and proxies have not been tried.
- Touch dragging on a real phone and a real screen reader have not been tried.

**If you installed 0.0.1,** the images moved to `ghcr.io/theneighborhoodnerd/`: see "Updating" in
the [install guide](docs/INSTALL.md#updating-bottleship).

## 0.0.1 (2026-12-03)

The first version for a few testers. **Its security has not been independently
reviewed.** Findings from our own review that are not fixed here are planned for
0.0.2.

### What's new

- **Visitor map, the map look**: the world with each country shaded by its requests from
  GeoMetrikks, its numbers above and the countries' table below (country shapes: Natural Earth,
  public domain).
- **GeoMetrikks** (GilbN's visitor map) as an app connection, and a **Visitor map** board item:
  requests, visitors and countries over the last day, week or month, and the countries with their
  counts, as a list or a table. Countries and counts only, admins only to start. Guide:
  docs/GEOMETRIKKS.md.
- **Access log for GeoMetrikks** (Settings → Proxy → More, off by default, the Admin's): Caddy writes a
  log of visits for GeoMetrikks' map, without queries or headers, and leaving out addresses with a
  secret in their path (heartbeats); saved only if Caddy takes it. Path set by `BOTTLESHIP_CADDY_ACCESS_LOG`.
- **Posters on board items** (widget faces, part 4): Streams and Latest items can show "Cards with
  pictures", each line beside its poster from your Jellyfin or Plex. Bottleship fetches them while
  it reads the app and keeps them in memory only; viewing a board never asks an app for anything.

### Security

- A security audit of the whole project (#390): no critical or high findings. Fixed: usernames can't
  hold invisible characters (a name that looks exactly like someone else's); someone elsewhere can't
  push out a person's passkey sign-in or block their address that way; the Mail test button is the
  Admin's and counts with invite emails; turning two-factor on signs out other browsers; "admin pages
  only from home" covers Machines and Containers; the activity log is tidied hourly; heartbeat
  addresses are checked before the database; page picture names are encoded.
- The check that keeps an app's key off board items now also covers table cells (shown since the
  table look came in); a line showing the key there is dropped.

- **Network side panel** (Network plan, part 4): a device clicked on the map or in the Clients or
  Gear list opens beside the map, with everything its own page has. Without JavaScript the link opens
  that page as before.
- **Network map** (Network plan, part 3): Wi-Fi links are drawn dashed and cables solid, with a
  legend; an access point linked over Wi-Fi (mesh) shows it, as UniFi reports. Offline gear is greyed.
- **OpenDyslexic** among the fonts on Settings → Look, for readers with dyslexia. It ships inside
  Bottleship like the other fonts, so nothing is fetched from elsewhere. Choosing **Geist** there
  now saves too; before, the database refused it.
- **Air quality** (#116): a board item and an app tile for Open-Meteo's air quality at a place you
  connect: the air quality index (European in Europe, US elsewhere, or the one you choose) and what it
  means, the UV index, PM2.5, PM10, ozone, nitrogen dioxide and pollen. Only the place rounded to
  about 10 km is sent. Homarr's Air Quality items come over with the import.
- **Time-limited access** (#315): an invite can give the accounts it makes a number of days, counted
  from when each person joins (no end, 7, 30, 90 or 365 days, or a number from 1 to 3650). When the time
  is up the account is **locked**, never deleted: they can't sign in by any way (password, code,
  passkey, Jellyfin, Plex or another sign-in service), their open sessions end at once, and the apps
  behind the gate close. They are told "Your access has ended. Ask the admin who invited you." only after
  they have proved who they are. Admins never run out of access. The People page lists who is ending
  soon and who has ended, and an admin can give more time, remove the end, lock or unlock, each with the
  usual rank rule and a line in Activity. A member with a confirmed email gets one warning three days
  before. Admins can ask to hear when someone's access ends (the new "someone's access ends" alert).
- **App actions** (#116): an admin with two-factor can pause and resume everything in qBittorrent and
  NZBGet, and turn Pi-hole's blocking off (for 5 or 30 minutes, or until turned on) and on, from a board
  item's **Actions**. Each is asked after confirming it's you, sent once, and written in Activity with how
  it went; the Admin hears of a Co-Admin's. Only Bottleship's own integrations can act, not plugins'.
- **Tables on boards**: Downloads and Streams items have a **Look** setting, a list (as before) or a
  table with a column for each value and a total row. Streams can now also show what Tracearr sees
  playing on all its servers: who, on what, the quality, direct play or transcode, and how far along,
  with the number streaming and the total bitrate. Like Jellyfin's and Plex's, it starts admins only.
- **Home boards** (#116): anyone signed in can make a board their own home (**Make this my home**, under
  the board), and an admin can give a group a board in Settings → Homepage. A person's own choice comes
  first, then their groups', then the choice for their rank; a board they may not see is passed over.
- **App widgets for boards** (#116): downloads (qBittorrent, NZBGet), missing and queued media (Sonarr,
  Radarr, Lidarr), the newest media and what is playing (Jellyfin, Plex for playing), DNS blocking
  (Pi-hole), media requests (Seerr) and indexers (Prowlarr). Each app is asked only for what an item
  shows. Downloads and what is playing start with admins only. Homarr's import makes these items too. Names from Organizr with `&` or quotes in them are
  shown as they were typed.
- **Background pictures for boards** (#116): a PNG, JPEG or WebP up to 8 MB, on the board's settings
  page, seen by whoever may see the board. Cards stay solid enough to read on it. Pictures go into
  backups.

### Changed

- **Machines looks like every other menu item** when no machine with Ghostship is added yet: no
  dimmed icon and no slanted words. Ghostship is optional, so the menu shouldn't hint that something
  is missing. The tooltip still says what the page needs.
- **No more "Take off my menu" buttons** on Dashboards, Status, Network, Machines, Containers and
  Security. They were in the way once the menu was set up. Choose what is in your menu in the menu
  settings; nothing else about the menu changes.
- **Gothic's bats** cross the sky as a loose swarm, all heading left, each beating its wings in its own time. A
  small bat crosses the moon, and three bats roost under the crow's branch: when the pointer comes near,
  two take off, circle and come back, while the third sleeps on. With less motion, nothing moves.
- **Optional features, off by default** (#301): intrusion alerts (Suricata), Prometheus metrics,
  publishing from Git and contact forms each have a switch in **Settings → Optional features**
  (two-factor admins). A new install starts with all four off and hides them; one that already used a
  feature keeps it on. Switching a feature off hides its pages and menu entry, stops it working and keeps
  what it saved. Upload tokens for websites keep working with Git off.
- **No Google or YouTube search.** Search engines start with DuckDuckGo only. Google and YouTube
  engines, including ones added earlier or brought in from Homarr, are taken out on upgrade, and
  Settings and the import refuse them.
- **Importing from Homepage, Homarr or Organizr** (#296): the list has an **Add** column, ticked to
  start with, with **Tick all** and **Untick all**, instead of "Leave out". Addresses are checked
  while the file is read, and the import ends on a page saying what was added and what wasn't.
  An import skips addresses written as shortened or unusual numbers, and names on Bottleship's or
  Caddy's admin port that couldn't be looked up in time.
- A dashboard's editing pages have a **Delete** link (#296), to the same question as Settings →
  Dashboards.

### Fixed

- **The Caddy page says what "Write the file only" needs** (#422): it still asks Caddy's admin address to
  check the file, and the page, the error for a folder Bottleship can't write, and the Caddy guide now
  say so, including that the folder must be writable for the user Bottleship runs as.
- **Forgot-password blocks can be lifted**: when too many "Forgot your password?" tries stopped an
  address, the blocked list, its unblock button and `bottleship unblock all` now include it. Before,
  only the 15-minute wait could end it.
- An import with a slow or half-broken name server no longer runs out of time and stops half done
  (#296): it saves everything together or nothing.

### What's in it

- **Whole Homarr boards** (#261): the import reads Homarr's own database (1.0 and later) and makes its
  boards here, items where they were, without reading its accounts, keys or passwords. See
  [docs/IMPORT.md](docs/IMPORT.md).
- **Search** (#116): Ctrl or Cmd and K (or the top bar's magnifier) finds boards, what is on them, apps,
  pages and, for admins, settings; `!ddg cats` searches with a search engine (Settings → Search engines).
  It finds only what you may open, and works without JavaScript as a page.
- **More for dashboards** (#116): countdowns, a timer with Pomodoro, a notebook written in Markdown
  (admins can tick its boxes on the board), frames that show another page, the weather, news feeds
  together, and a calendar of what comes next from your apps. All are added with **Edit on the
  board**. Frames are off until you switch them on for a board, and only that board's frame
  addresses can load. A copy of an item now keeps who may see the original.
- **Newer base image:** Bottleship's and Ghostship's containers are built on Debian 13 instead of 12
  (image scan of 2026-11-25, #255), with current certificates and time zones.
- **Settings pages, redesigned** (design reviews #201 and #234): every page opens the same way (a
  heading, one or two sentences, the rest under "How this works"), each part is one card, empty
  lists say what to do next, and long choice lists come in groups. Proxy shows its four steps as
  cards marked Done or To do; Look chooses every theme the same way and has a colour picker;
  durations read "1 day"; the Email services are buttons. Checked against WCAG 2.2 AA with
  axe-core on all 35 pages.
- **Co-Admins and the Admin's own accounts** (security review of 2026-11-23): plugins,
  integrations, the watcher machine, Plex, Jellyfin, sign-in services, the proxy (Caddy, edge
  warnings, Pi-hole) and the proxy's key are the Admin's alone; on a machine the Admin added, a Co-Admin can't control
  containers or services, read logs or change what it allows. The Admin is told when a Co-Admin
  changes backups, app connections, metrics tokens or Git publishing. Settings and sign-in pages
  load no custom or plugin CSS.
- **Alerts keep room for what matters:** 10 of each place's 30 alerts an hour are kept for sign-in
  and Co-Admin alerts, so a flood of others (intrusion alerts included) can't crowd them out; one
  machine gets at most half of the intrusion alerts; and an alert that reached nobody gives its
  place back.
- **Logs explain common problems:** on a container's Logs page, a line like "address already in
  use" or "no space left on device" gets a short explanation under it: what it means and what to
  try. Bottleship knows 18 common ones, and a plugin can add more for its apps
  (`log-help/<key>.json`, see [docs/PLUGINS.md](docs/PLUGINS.md)). The same words every time;
  nothing is sent anywhere.
- **Tuwunel** (Matrix, #265): a tile with its accounts and rooms, and accounts for invites, made with a
  one-use registration token so a name someone already has is never touched. Checked with Tuwunel
  2.0.0. See [docs/MEMBERS.md](docs/MEMBERS.md).
- **Nextcloud Calendar:** a tile with the next two weeks of a Nextcloud calendar, repeating events
  included (Nextcloud works them out). Set-up: [docs/INTEGRATIONS.md](docs/INTEGRATIONS.md).
- **EverShop** (plugin library): a tile with an online shop's orders, sales and today's orders.
  Sign-ins that hand out a token can now send it as `Bearer <token>` (`value` in a `login`
  sign-in, see [docs/INTEGRATIONS.md](docs/INTEGRATIONS.md)).

- **More themes and colours:** two new themes, **Disability Pride** (the flag's straight, soft
  stripes) and **Autistic Pride** (the infinity sign in gold, rainbow or red), both calm and still;
  nine more flags in **Pride**; eight plain colour themes, light and dark; more colour sets in the
  other fun themes; and ready-made accent colours. Default's light side is now light grey, not
  white. The accent check now looks at the colour set you picked. Guide:
  [docs/THEMES.md](docs/THEMES.md).

- **A new logo:** the website's ship in a bottle, in the top bar, the browser tab and on a phone's home
  screen. An icon you chose stays. On narrow phones every button in the top bar stays on the screen.
- **A new Default theme:** the website's dashboard look. Dark is near-black with cobalt, violet and magenta;
  light stays light grey. A wide search field, a round account button, menu groups, and on Home a greeting,
  tiles that say whether each service answers, and, for an admin at home, the machine, uptime and activity.
  Geist is a new font choice. The other themes are as they were.
- **Gothic is torn cloth, Cyberpunk a real board** (#260, #267): every edge in Gothic is ragged, from the
  boxes, top bar, menu and page edges to buttons, fields, tabs and pop-ups, with broken thread for the
  dividing lines, in every colour set; the bats beat their wings. Focus rings stay whole and high
  contrast keeps plain boxes. Cyberpunk's background is one large circuit board with many kinds of part
  (chips, coils, connectors, capacitors) joined by routed traces.
- **Fun themes with scenes:** Gothic, Punk, Pirate, Cyberpunk, and the new **Rainbow Vomit** and
  **Pride** each draw a scene behind the pages, use their own typefaces, and come in colour sets
  (Pirate has a dark and a light ship; Pride has a day parade, a night club and 18 flags). The
  admin picks a set on Settings → Look; each person can pick their own on their account page.
  Scenes switch off for high contrast, less motion and forced colours. Guide:
  [docs/THEMES.md](docs/THEMES.md).

- **The admin menu is tidier:** four groups, **Site, Accounts, Server, System**. Pages, Users
  and Sign-in options have tabs; apps on the server are set up from Pages, like subdomains.
  Applying a theme is one step, with **Undo** in case it goes wrong. Some pages have new
  names: **Proxy**, **Email**, **General**, **Visitors** and **Tolkiens** (where program tokens
  live).

- **Sign in with other services:** AuthPortal, Pocket ID, Authentik, Keycloak, Google and any
  other OpenID Connect service; **sign in with Plex** (only people your server is shared with);
  and **passkeys** (a phone, a security key or this computer's fingerprint or face). One person
  can **link** a password, Plex and Jellyfin to the same account; linking is never automatic.
  Guides: [docs/OTHER-LOGINS.md](docs/OTHER-LOGINS.md), [docs/PLEX.md](docs/PLEX.md),
  [docs/PASSKEYS.md](docs/PASSKEYS.md).

- **Cloudflare** (Settings → Cloudflare): off, a **tunnel** (no ports opened on the router), or
  **direct** (Bottleship keeps your domain's address pointed home). Guide:
  [docs/CLOUDFLARE-TUNNEL.md](docs/CLOUDFLARE-TUNNEL.md).

- **Ghostship**, a small optional container for each machine: its readings (CPU, memory, disks,
  temperatures), a **container map** of what runs where, and a **host watch** that notices
  changed system files and failed SSH sign-ins. Guide: [docs/GHOSTSHIP.md](docs/GHOSTSHIP.md).

- **Network map** (Settings → Network): the devices your router, UniFi, Pi-hole and Ghostship can
  see, drawn as a map and a table, with names and makers filled in where they can be found. A
  device's page shows which services answer, and can **wake** it over the network through a
  machine that saw it. Guide: [docs/NETWORK.md](docs/NETWORK.md).

- **Security page:** **Suricata**'s alerts for admins, by device and port. When an app can be
  opened around the sign-in, the warning says whether anything was aimed at that door in the last
  30 days. Guide: [docs/SURICATA.md](docs/SURICATA.md).

- **More than one site** (Settings → Sites): one Bottleship can run several sites, each on its
  own domain with its own pages, look, name and "page not found" page (chosen on Pages). Visitors
  to a second domain see only that site; signing in there goes through your main domain, and
  Settings stays on the main domain. Users → Page access shows one site at a time. Caddy and
  Cloudflare get each site's domain. Guide: [docs/CLOUDFLARE-TUNNEL.md](docs/CLOUDFLARE-TUNNEL.md).

- **Machines watch more:** Ghostship shows graphics cards, **system services** (apps run directly
  by systemd, like Caddy or Plex) and **drive health** from SMART, and you're alerted when a drive
  says it is failing or has sectors it can't read. Settings → Machines now shows the set-up for
  **Podman** first, as a quadlet file, and the Docker command after it. Guide:
  [docs/GHOSTSHIP.md](docs/GHOSTSHIP.md).

- **Watching more:** widgets keep their numbers and draw them over time, and an **alert** can
  fire on any number. Uptime can check a TCP port or a DNS name, wait for **heartbeats** from
  jobs Bottleship can't see, and checks the certificates of the https apps it watches.
  Bottleship's own numbers are at `/metrics` for Prometheus, behind a scrape token. Integrations
  can read Prometheus numbers too.

- **Many more apps:** built-in integrations for Vaultwarden, Immich, Nextcloud, PeerTube, Invoice
  Ninja, NZBGet, qBittorrent, Audiobookshelf, Komga, Stash, Tracearr, Listenarr, Kapowarr,
  Bookshelf, Sportarr, Whisparr, UniFi Network, Grimoire, Logchef, Warpgate, Proxmox, Home
  Assistant, Forgejo and Gitea, Matomo, Ollama, OctoPrint, World Monitor, Glances and Netdata;
  news feed, weather and server health tiles. Bazarr, AdGuard Home and Transmission moved to the
  plugin library (a plugin whose reads send requests asks for that permission, and the install
  page lists each request).
  Tiles for apps that show private activity start admins-only.

- **Accounts in more apps:** an invite can also make the member's account in Immich, Nextcloud,
  Komga, PeerTube, Audiobookshelf, Seerr, Vaultwarden and Matrix, and a **Stalwart mailbox**.
  When a member leaves, their mailbox is locked, not deleted, so their mail is kept.

- **Import** your apps from Homepage, Homarr or Organizr (Settings → Dashboards). Guide:
  [docs/IMPORT.md](docs/IMPORT.md).

- **The plugin library** is signed with a new key, and Bottleship looks for it at
  `https://bottleship.tech/library`.

- **Code plugin logs say plainly why a call stopped:** "it did too much work in one call" or "it
  ran longer than 2 seconds", instead of the runtime's own words.

- **Far fewer disk writes when idle:** Bottleship no longer rewrites a database page every
  second while nothing is happening (measured on a Raspberry Pi 4: about 470 MB a day idle). Kinder
  to SD cards.

- **Fixed: memory grew with every sign-in.** Each password check uses a 19 MB block, and the
  C library kept the freed blocks: on a Raspberry Pi 4, 180 sign-ins took Bottleship from 39 MB to
  over 1 GB, enough to get it stopped on a 1 GB board. The image now tells the library to hand
  them back; the same test stays at about 21 MB.

- **Code plugins:** a plugin may bring a small program, run sealed off in a WebAssembly sandbox
  (no internet or files, 2 seconds and 32 MB per call, only the permissions you approved). It can
  react to events and draw blocks on pages. Unsigned code needs "Allow unsigned code plugins".
  Guide: [docs/PLUGINS.md](docs/PLUGINS.md#code-plugins).

- **The Standard theme is now called Default** (2026-11-18). Only the name changed; sites
  already using it stay on it.

- **Co-Admins and the Admin's tokens:** a Co-Admin may revoke a program token the Admin made, and
  the Admin gets a notification saying who did it (2026-11-18).

- **Free-space checks:** backups and restores check for disk space before writing (keeping 64 MB
  spare), and say plainly when there isn't enough instead of filling the disk.

- **Uptime and a status page:** every app, connection and website is checked each minute (real
  answers, not just an open port), with history, notifications when something goes down, and a
  public or members-only page at `/status` with the names you choose. Guide:
  [docs/UPTIME.md](docs/UPTIME.md).

- **Notifications** (Settings → Notifications): alerts to ntfy, Gotify, Discord or email, with a
  test button: certificates and domains about to run out, an admin signing in from somewhere new,
  many wrong passwords, failed or missing backups. Guide: [docs/ALERTS.md](docs/ALERTS.md).

- **Accounts in apps (onboarding):** an invite can also make the member's Jellyfin account; members
  can ask for one and an admin agrees (Settings → App access); deleting someone removes the app
  accounts Bottleship made. People see what each app is sent before joining. Guide:
  [docs/MEMBERS.md](docs/MEMBERS.md).

- **Bottleship's API:** tokens for programs (Settings → Tokens), each holding only the powers you
  tick (the same as plugins): read or change a collection's rows, read an app connection, and be
  sent events, signed. Guide: [docs/API.md](docs/API.md).

- **Publish from Git:** pushing to a Forgejo, Gitea or GitHub repository can publish a website's
  new version by itself, either from your build job with a **token** (Settings → Tokens: each
  token publishes one website and nothing else, shown once, revocable, logged) or by Bottleship
  fetching the branch when the Git server's webhook says you pushed. Guide:
  [docs/PUBLISHING.md](docs/PUBLISHING.md).

- **Contact forms:** a line that is only `{{contact form}}` on a page draws a form. Messages are
  kept in **Settings → Messages** and emailed to admins with a confirmed address (if email is set
  up). Spam is kept out without Google or any outside service: a hidden box only programs fill,
  a signed ticket in each form (no sending within seconds, or days later), five messages an hour
  and ten a day from one address, and link-heavy messages held apart and not emailed. Past 100
  messages a day, new ones are still kept but held; at most ten emails an hour. Works without
  JavaScript. Behind a proxy Bottleship doesn't know (a Cloudflare Tunnel, say), every visitor
  looks like one address, so the per-address limits apply to everyone together.

- **The official plugin library** (Settings → Plugins → **Check the library**): plugins checked
  and signed by Bottleship's makers, fetched only when you press the button and refused unless
  the signature and file check out. Goals now comes from the library instead of being built in
  (an installed Goals stays). Guide: [docs/PLUGINS.md](docs/PLUGINS.md).

- **Integrations** (Settings → Integrations): how Bottleship reads each app is now a small data
  file, not built-in code. Jellyfin, **Plex**, Pi-hole, Sonarr, Radarr, **Lidarr**, **Prowlarr**
  and **Bazarr** come built in, each with an on/off switch. A plugin can bring its own integration
  (it replaces the built-in one until the plugin is removed). Widgets can now show numbers in
  boxes, bars, and calendar days. Guide: [docs/INTEGRATIONS.md](docs/INTEGRATIONS.md).

- **App connections** (Settings → App connections): set each app up once, its address (now
  `https://` too) and its key, with a **Check it** button. A saved key only ever goes to the
  address it was saved for. Apps with **their own certificate** (Proxmox, TrueNAS, UniFi…):
  Bottleship shows the fingerprint, you confirm it, and only that certificate is trusted.
  Widget tiles now read through connections (existing tiles moved over by themselves).
  **Capabilities:** the "This plugin wants to…" page lists what a plugin may do, in plain
  words, and nothing outside that list is allowed. **Events** (a member joined, an app went
  down, a backup finished…) are delivered to what may hear them. Guide:
  [docs/CONNECTIONS.md](docs/CONNECTIONS.md).

- **Edge security** (Connect to Caddy): Bottleship still refuses visits that don't come
  through your Caddy, and now **tells you**: a notice on the Settings overview and a list on
  Connect to Caddy (a visit straight to its port, your Caddy's key used from outside, a proxy
  in front of Caddy). **Make a new key** for Caddy without locking anyone out. **Daily
  self-tests** check Caddy replaces made-up details, each app behind the sign-in stays shut
  without one, and Caddy still runs Bottleship's settings. Apps now get a **signed**
  `X-Bottleship-User-Signature`, checkable with the public key at
  `/.well-known/bottleship-user-key`. **Pi-hole 6** can send home devices straight to Caddy
  with one button. nginx and Traefik are now "advanced, not supported". Guide:
  [docs/CADDY.md](docs/CADDY.md).

- **Collections** (Settings → Collections): small tables you fill in, like each month's
  donations, shown on pages with a line like `{{block donations}}`, on subdomains with
  placeholders like `{{bs:donations.raised}}`, and to a site's own scripts at
  `/data/donations.json`. They update as soon as you save a row. Choose who can see each one and
  who besides admins can change its rows; every row keeps its last 20 versions. Guide:
  [docs/COLLECTIONS.md](docs/COLLECTIONS.md).
- **Goals**, the first plugin that comes with Bottleship: a progress bar for donations or any
  other goal. Switch it on in Settings → Plugins.
- **Plugins** (Settings → Plugins): add themes, page templates and a look of their own from a
  `.zip` file. Bottleship first shows **"This plugin wants to…"**, built from the plugin's files,
  then installs it when you say so. Switch plugins off and on, or remove them. Plugins are data
  only: nothing in one runs as a program. Theme packages are now added here (each becomes a plugin
  with one theme). If a plugin's look hides the buttons: `/plugins-off` in your browser, or
  `bottleship plugin off all` on the server. Guide: [docs/PLUGINS.md](docs/PLUGINS.md).
- **Five more built-in themes** on Settings → Look: **Harbour** (harbour blue and sea teal,
  round corners, the rounded Nunito typeface; light or dark), **Gothic** (always dark: black and
  deep violet, rose-red links and old gold, the book typeface Literata), **Punk** (hot pink,
  black and safety yellow, square corners; light or dark), **Pirate** (parchment and ink, Literata,
  lantern light on dark screens) and **Cyberpunk** (always dark: neon cyan, yellow and magenta on
  near-black). Every one passes the same readability check as themes you add.
- **Safer sign-in:** five wrong tries now stop an address for a full 15 minutes after the last
  one (slow guessing used to be stopped for only about a minute). New
  `bottleship unblock <username>` for one account. A new password must differ from the one you
  have. Your account page shows your rank (Co-Admin, Power User…).
- **Container health check:** Docker now shows whether Bottleship is healthy
  (`bottleship healthcheck`).
- **Dashboards:** the editor never says a change was saved when it wasn't, keeps a new size when
  you press "Save tile", and undoes a resize that was interrupted.
- **Homepage:** deleting the page, dashboard, subdomain or app someone's Home showed puts their
  Home back to the default (a new page could otherwise take its place).
- **Uploading a subdomain's files** checks there is room on the disk first, and says how much is
  needed and free, so an upload can't fill the disk and stop every other save. A zip whose files
  share bytes (made by hand, never by a zip tool: a tiny upload that unpacks huge) is refused as
  damaged.
- **App gate:** signed-out visitors could reach a real page of a protected PHP or Java app with an
  address dressed up as an icon (`/index.php/favicon.png`). Now refused.

- **"Websites" are now called "Subdomains"** everywhere you read them (the sidebar, Settings,
  Home, maintenance, the activity log and the guides): a subdomain is a separate site with its
  own address, like blog.example.com. **Pages** keep their name. The addresses (`/sites`,
  `/admin/sites`) are unchanged.

- **Make the look yours, without CSS:** Settings → **Look** (was Theme) picks a theme, an
  **accent colour** (checked as you type, so words stay readable), one of three **fonts** that
  come with Bottleship (Atkinson Hyperlegible, Literata, Nunito), **corners** (square, small,
  round) and a **background picture** for the sign-in screen and public pages. **Preview** it
  first; nobody else sees it until you **use** it. Add more themes as **theme packages** (a `.zip`
  with a `theme.json`), checked for readable colours. **High contrast** left the theme list:
  everyone can now turn on **high contrast, larger text or less motion** for themselves on their
  account page. See [How Bottleship looks](docs/THEMES.md).

- **A real homepage:** Bottleship's own address is now **Home**, and **Settings → Homepage**
  says what it shows each kind of person: the sign-in screen (visitors, the default),
  **Bottleship Home** (your name, tagline, a welcome message and tiles for everything the
  person may open), **your own Home** (an HTML page or zip you designed, full screen, with
  undo), a page, a dashboard, or an app or website it opens straight away. Signed-in people
  always have Bottleship Home at `/home`. See [Your homepage](docs/HOMEPAGE.md).
- **Fixed:** signing in (and every other form) was refused in Chromium and Firefox when
  Bottleship was opened at a plain `http://` home address rather than `localhost`.

- **A new layout, like Organizr:** after signing in you land on **Home**, everyone gets one
  **sidebar** of icons (Home, Dashboards, then your pages, websites, apps and links, and
  **Settings** at the bottom for admins). Fold it down to icons, or on a phone slide it in from
  the side. Each person can switch **light, dark or follow my device** from the top bar. All
  admin work is now under **Settings**, grouped with short names and a menu beside every page
  (`/settings` leads there too). New **Branding** page: the name, a **tagline**, a square
  **icon** and an optional wide logo (the name and logo moved here from General). Until you
  choose, Bottleship shows its own logo. New **Sidebar** page: rename items, hide, reorder,
  add links, and give each item an icon: a built-in one, one you upload, or any of thousands of
  app icons from selfh.st (CC BY 4.0), downloaded when you pick one and kept in Bottleship (a
  switch in General turns downloads off). Everything also works with no JavaScript. Browser tab
  titles now read `Page – Name`.
  Links in the sidebar are for admins only until you choose who else sees them. A renamed
  page shows its new name in the sidebar at once, and a deleted one leaves nothing behind. The
  light/dark choice for visitors is a small cookie (listed in the privacy notes), and the button
  is hidden for themes that have one set of colours.

- **A new look:** admins get a **sidebar** with the admin pages in four groups
  (People, Content, Connections, System), and the menu now shows which page you
  are on. Rounded buttons, cards with soft depth and a gentle glow, and fresh
  Standard colours in light and dark. Paper, Midnight and High contrast keep
  their own colours. The admin home lists its pages in the same four groups.
- **Running your site:** an **announcement banner** (with an end date, for
  everyone, signed-in people or groups), a **"back soon" page** for a website,
  an app or the whole site (admins still get in), **private visitor counts**
  (no cookies, nothing personal kept) and a **note when a new Bottleship is out**
  (can be switched off). Apps that are down get Bottleship's "back soon" page
  from Caddy. See [Running your site](docs/RUNNING.md).
- **Invites for a whole club, and a members area:** an invite can now let in
  several people (1 to 50), as a link, a **QR code**, or a short **code to
  type**, and can be emailed when mail is set up. The Invites page shows how
  many have used each invite and who joined. See
  [A members area](docs/MEMBERS.md).
- **Email (optional):** connect a mail service on the new Mail page (presets for
  Fastmail, Gmail, iCloud, Outlook.com, Proton Bridge, Zoho, Stalwart and
  others), and send a test email. Only an admin signed in with two-factor can
  change it. See [Email in Bottleship](docs/MAIL.md).
- **Email addresses on accounts (optional):** set by the person or an admin,
  and confirmed by a link before Bottleship uses them.
- **Sign in with Jellyfin (optional):** connect Jellyfin on the new Jellyfin
  page; people sign in with their Jellyfin password (Jellyfin checks it), and
  get a User account the first time. **Import users from Jellyfin** adds
  everyone at once. No passwords are ever copied. See
  [Signing in with Jellyfin](docs/JELLYFIN.md).
- **Site polish:** a site description and logo (also the browser tab icon) on
  the Settings page, link preview cards for the sign-in page and public pages,
  a description for each page, `robots.txt` and `sitemap.xml` that name only
  pages open to everyone (and the same basics for hosted websites that have
  none), friendly "page not found" pages (Bottleship can show one of your pages),
  **Redirects** for old addresses, a **Privacy** page template, and on the
  account page **Download my data** and **Delete my account**. See
  [Privacy in Bottleship](docs/PRIVACY.md).
- **Forgot your password?:** a reset link by email, or "tell an admin" for
  people with no email address (shown to the Admin and Co-Admins, and emailed
  to them if mail is set up).

- **One container**, for x86. ARM (such as a Raspberry Pi) images come in a later release. See
  [Installing Bottleship](docs/INSTALL.md).
- **First-run setup:** you make the admin account. There is no default
  password.
- **Accounts:** ranks (Admin, Co-Admin, Super User, Power User, User), groups,
  and two-factor with recovery codes.
- **Invite links:** the normal way to add people. They choose their own
  username and password, and join as a User.
- **New passwords:** an admin can give another person a new password, which
  Bottleship makes. `bottleship reset-password` on the server is the way in when nobody can
  sign in as an admin.
- **Guessing limits:** five wrong tries from one address stop it for 15
  minutes. Admins can lift a block.
- **Activity log:** sign-ins, failed sign-ins, and admin changes, kept for a
  number of days you choose.
- **Websites:** upload a zip, keep 5 versions, choose who may see each one.
- **Dashboards** with app tiles and widgets (Jellyfin, Pi-hole and others),
  **pages** from templates, and **themes**.
- **Caddy:** Bottleship writes its part of your Caddy settings. Apps can be put
  behind Bottleship's sign-in (a login gate).
- **Home network or online:** Bottleship starts answering only devices at home.
- **Backups:** locked with a passphrase, daily if you want, and restored on a
  fresh Bottleship in the browser or with `bottleship restore`. See
  [Backing up Bottleship](docs/BACKUPS.md).

### Known limits

- **The security has not been independently reviewed yet.**
- People sharing one address (a household seen from the internet, a phone
  carrier) are stopped together after five wrong tries. Behind a Cloudflare tunnel this
  covers every visitor, because each one is recorded with the address of the machine running
  Caddy, and the "new place" alert can't tell visitors apart. A fix is planned for 0.0.2.
- No update notice during the alpha: the update check asks the project's private server, so
  it finds nothing. You'll be told about new versions; see "Updating" in the
  install guide.
- "Home network only" has been tried from a real phone network (5G), both on a direct route
  and behind a Cloudflare tunnel (see the lockout limit above). Other networks and other proxies
  have not been tried.
- Ghostship on rootless Podman: tried on one machine (dev-box), not yet on a Pi.
- **No ARM image yet:** 0.0.1 is published for x86 only, so a Raspberry Pi can't use it. The
  Pi 4 checks were last run on an earlier build, and the ARM build is put off until 0.0.2. Not tried on a Pi 4 with 2 GB or a
  Pi 5, and the Pi guide hasn't been followed from a blank card.
- Touch dragging on a real phone and a real screen reader have not been
  tried.
