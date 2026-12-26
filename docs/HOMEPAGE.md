# Your homepage

Bottleship's own address (for example `https://example.com/`) is **Home**. You choose what Home
shows in **Settings → Homepage**, with one choice for each kind of person.

| Who | What Home can show | Until you choose |
|---|---|---|
| Visitors (not signed in) | The sign-in screen, Bottleship Home, or a page, app or subdomain that is open to everyone | The sign-in screen |
| Users, Power Users, Super Users, Admins | Bottleship Home, a page, a dashboard, or an app or subdomain (Home opens it) | Bottleship Home |

Someone who was on their way to a particular page still goes there after signing in. People
who are signed in can always open Bottleship Home at `/home`, whatever Home shows them.

If a choice can't be used for someone (it was deleted, it isn't open to them, nothing is
uploaded yet, or it's an app while Bottleship is still on the home network only), they get
Bottleship Home instead, or the sign-in screen if they aren't signed in. The Homepage screen
shows a warning next to that choice.

## Bottleship Home

The built-in Home. It shows your site's name and tagline (from **Branding**), a welcome message
you write on the Homepage screen, and a tile for each app, subdomain, page and dashboard the
person may open. The tiles follow the sidebar: names, icons and hidden items carry over.
Untick a group (apps, subdomains, pages, dashboards) to leave it off. It takes its colours from
your theme.

The welcome message is plain text, up to 2000 characters. A blank line starts a new paragraph.

## Build your own

A page you designed, shown full screen with no Bottleship menu around it. It is on **Settings → Homepage**, under **Build your own**:

1. Pick who it is for, choose an HTML file (or a zip with `index.html` at the top and its pictures, CSS and scripts in it), and press **Upload and use**.
2. Bottleship makes a page called Home, shown full screen, and chooses it for that audience. The other audiences stay as they were.

Who can open the page follows who you picked: a page for visitors is open to everyone, one for Users to
anyone signed in, one for Power Users or Super Users to that rank and higher, and one for Admins to
admins only. Choosing the same page for someone else doesn't change this; change it under **Pages**.

Relative links (`css/home.css`, `pictures/logo.png`) work the same as anywhere on the web. **AI instructions** on the same page holds the rules to give an AI that writes the page, with a **Download as AGENTS.md** button.

The page is an ordinary page: change it, or paste HTML into it, under **Pages**.

Every upload is kept as a version (the last five). To go back, press **Use this version** next
to an older one in the page's editor. An AI can make the page for you: see
[Making a page with AI](AI-PAGES.md).

A Home uploaded before 0.0.2 moved over by itself: it is a page called **Home** (`/p/home`, or
`/p/own-home` if that name was taken), shown full screen, with its versions and allowed sites,
open to the lowest rank that had it, and the Homepage screen picks it wherever it picked your
own Home. Admins got an alert.

Links to Bottleship's own pages (`/login`, `/dashboards`, `/p/help`) work as normal links. To
let visitors sign in, link to `/login` with `target="_top"`, or put
`<bottleship-sign-in place="center"></bottleship-sign-in>` in the page: visitors who aren't
signed in then get Bottleship's own sign-in box over your page (`place` can be `center`,
`start` or `end`). The box is Bottleship's, so your page never sees what is typed in it.

### Ready-made Homes: Sign in and Welcome

Two page templates start a Home for you (#461). Make one in **Pages** (under **New page**),
then pick it in **Settings → Homepage**. Both are open to everyone, shown full screen and use
your theme. Edit or replace their HTML like any page.

- **Sign in**: a slow slideshow of pictures from your media libraries behind Bottleship's
  sign-in box. Choose the libraries under **Backdrops for the Sign in template** on
  **Settings → Homepage** (none are ticked at first; you need a Jellyfin or Plex connection
  with its key). Bottleship fetches six pictures once a day through the connection and serves
  them itself at `/home-backdrops/1` to `/home-backdrops/6`, so visitors never contact your
  media server. Anyone who can see the page sees the pictures. For people who ask their device
  for less motion, one picture stays still.
- **Welcome**: your site's name, what you write about it in **About your site** (it starts
  with your site description from Branding), your sign-in message, a **Sign in** button, a
  link for invite codes, and the pages open to everyone. It is a snapshot made when you make
  the page: change the HTML to update it. Left empty, "About your site" shows nothing to
  visitors.

### Things to know

- **Its files aren't private once someone can see the page.** They are served under a folder
  with a long random name (`/p-files/…`) that only the page hands out, after its own access
  check, and that changes whenever the page is saved. Anyone who has the page open can share
  that address, though, so don't put anything private in it.
- Your page can't see which page someone came from, so a reset or invite link someone had
  open is never passed to it.
- **It's walled off from Bottleship.** Your page runs on Bottleship's own address, so for
  safety the browser treats it as a stranger: its scripts can't see who is signed in, can't
  read Bottleship's pages, can't keep anything in the browser (cookies, local storage), and
  forms on it can't change anything in Bottleship. Scripts, animations, and forms that send
  to an outside `https://` service (a contact-form service, say) still work.
- **It loads only its own files** (since #464): fonts, styles, scripts and pictures from
  other sites are blocked, so visitors' browsers never contact companies they didn't choose.
  The page's editor lists what your page asks for under **Files from other sites**. Press
  **Keep it local** to store those files with your page, or allow a site there, one at a
  time, after reading the warning. Videos and maps from an allowed site wait until the
  visitor clicks them. Link `/theme.css` to use your site's colours and fonts.
- If your page has its own `<base>` tag, Bottleship's comes first, so yours is ignored.
