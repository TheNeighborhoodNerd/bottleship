# Your landing page and homepage

Bottleship's own address (for example `https://example.com/`) shows one of two things, and you
choose both in **Settings → Landing and homepage**:

- the **landing page**, for people who aren't signed in (you don't need one), and
- the **homepage**, where people arrive once they are, with one choice for each rank.

| Who | What they can be shown | Until you choose |
|---|---|---|
| Visitors (landing page) | Nothing but the sign-in screen, or Bottleship Home, or a page, app or subdomain that is open to everyone | The sign-in screen |
| Users, Power Users, Super Users, Admins (homepage) | Bottleship Home, a page, a dashboard, or an app or subdomain (it is opened) | Bottleship Home |

A new site's first admin arrives on the homepage. Until a homepage choice is saved, admins see a
box there with two ways to choose one; nobody else sees it.

Someone who was on their way to a particular page still goes there after signing in, and a
person's own choice (**Account → Start page**) comes first. People who are signed in can always
open Bottleship Home at `/home`, whatever the homepage is.

If a choice can't be used for someone (it was deleted, it isn't open to them, nothing is
uploaded yet, or it's an app while Bottleship is still on the home network only), they get
Bottleship Home instead, or the sign-in screen if they aren't signed in. The settings screen
shows a warning next to that choice.

## Bottleship Home

The built-in Home. It shows your site's name and tagline (from **Branding**), a welcome message
you write on the settings screen (under **Bottleship Home: welcome message and what it lists**), and a tile for each app, subdomain, page and dashboard the
person may open. The tiles follow the sidebar: names, icons and hidden items carry over.
Untick a group (apps, subdomains, pages, dashboards) to leave it off. It takes its colours from
your theme.

The welcome message is plain text, up to 2000 characters. A blank line starts a new paragraph.

## Build your own

A page you designed, shown full screen with no Bottleship menu around it. It is on **Settings → Landing and homepage**: under **Make a
landing page** in the first part, or **Make a homepage** in the second.

1. Choose an HTML file (or a zip with `index.html` at the top and its pictures, CSS and scripts in it). For a homepage, also pick who it is for: everyone signed in, or one rank. Press **Upload and use**.
2. Bottleship makes a page called Home, shown full screen, and chooses it: as the landing page, or as the homepage of those you picked. The others stay as they were.

Who can open the page follows where you uploaded it: a landing page is open to everyone, a page for
everyone signed in to anyone signed in, one for Power Users or Super Users to that rank and higher, and
one for Admins to admins only. Choosing the same page for someone else doesn't change this; change it
under **Pages**.

Relative links (`css/home.css`, `pictures/logo.png`) work the same as anywhere on the web. **AI instructions** on the same page holds the rules to give an AI that writes the page, with a **Download as AGENTS.md** button.

The page is an ordinary page: change it, or paste HTML into it, under **Pages**.

Every upload is kept as a version (the last five). To go back, press **Use this version** next
to an older one in the page's editor. An AI can make the page for you: see
[Making a page with AI](AI-PAGES.md).

A Home uploaded before 0.0.2 moved over by itself: it is a page called **Home** (`/p/home`, or
`/p/own-home` if that name was taken), shown full screen, with its versions and allowed sites,
open to the lowest rank that had it, and the settings screen picks it wherever it picked your
own Home. Admins got an alert.

Links to Bottleship's own pages (`/login`, `/dashboards`, `/p/help`) work as normal links. To
let visitors sign in, link to `/login` with `target="_top"`, or put
`<bottleship-sign-in place="center"></bottleship-sign-in>` in the page: visitors who aren't
signed in then get Bottleship's own sign-in box over your page (`place` can be `center`,
`start` or `end`). The box is Bottleship's, so your page never sees what is typed in it.

### Ready-made pages

Two ready-made pages make a landing page in one press (**Sign-in page with pictures** and
**General information page**, under **Make a landing page**): the page is made and chosen for you. They are
also page templates under **Pages** (**New page**), called Sign in and Welcome. Both are open to
everyone, shown full screen and use your theme. Edit or replace their HTML like any page.

- **Sign in**: a slow slideshow of pictures from your media libraries behind Bottleship's
  sign-in box. Choose the libraries under **Pictures behind the sign-in page** on the
  settings screen (none are ticked at first; you need a Jellyfin or Plex connection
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
