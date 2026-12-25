# Making a page with AI

This guide is about the HTML of one page. For the look of the whole site (a theme, or custom CSS) there
are two texts of the same kind on **Settings → Appearance**: see [THEMES.md](THEMES.md).

Any page in Bottleship can show your own HTML instead of plain text (Pages → a page → **Your own
HTML**). An AI chat or coding assistant can write that HTML for you. Bottleship never talks to an
AI itself: you use whichever you like, a local one included, and paste or upload what it makes.

## The quick way: "Make this with AI"

1. Open the page in **Pages**, give it a title and, in **Description**, a sentence on what it is
   for.
2. Under **Your own HTML**, open **Make this with AI** and copy the text (the **Copy** button, or
   select it all).
3. Paste it into your AI and answer its questions.
4. Paste the HTML it gives you into **Paste HTML**, or upload the file (or the folder as a zip),
   and save.

The text already holds your page's name, what it is for, your site's colours and fonts, and the
rules below.

## When something is blocked: "Fix this with AI" or "Keep it local"

Pages load only their own files. If the HTML asks for fonts, styles, scripts or pictures from
another site (AI tools often do), Bottleship blocks them and lists them under **Files from other
sites**. Then either:

- press **Keep it local**: Bottleship downloads those files once and keeps them with your page, so
  visitors get them from Bottleship and the other site never learns they visited; or
- open **Fix this with AI**, copy the text, and give it to your AI: it names what was blocked and
  asks for a page that doesn't need it.

You can also allow one site for one page. The warning there says what that site learns about your
visitors.

## Editing the files with a coding assistant

**Download** a version from the page's list of versions. The zip holds the page's files and an
`AGENTS.md` with the rules below, which coding assistants (Claude Code, Cursor, Codex and others)
read by themselves. Zip the folder again and upload it: Bottleship leaves its own `AGENTS.md` out.

## Matching your site's look

Link `/theme.css` in the page's `<head>`:

```html
<link rel="stylesheet" href="/theme.css">
```

It gives your site's current colours, fonts and corners as CSS variables, so the page changes with
the site's look. The names are in rule 4 below.

## The rules

These are the rules the AI is given, word for word (Bottleship keeps this copy the same as the one
it uses):

# Rules for this Bottleship page

This folder is a page for Bottleship, a self-hosted website. Bottleship shows it inside a locked
box (a sandbox) and blocks anything it loads from other websites. Follow these rules, or the page
will look broken:

1. **Make one HTML file, or a folder with `index.html` at the top.** Link every other file with a
   relative path (`css/style.css`, `pictures/cat.webp`), never one starting with `/` or `http`.
   The only exceptions are `/theme.css` (rule 4) and `/home-backdrops/` (rule 8).
2. **Load nothing from other websites.** No CDNs, no font services, no script or style links to
   other sites, no analytics. Put the CSS and JavaScript in the page or in files in the folder.
   For fonts, use the system's own (`font-family: system-ui, sans-serif`) or put `.woff2` files in
   the folder. Pictures go in the folder too.
3. **Don't use cookies or browser storage** (`localStorage`, `sessionStorage`, IndexedDB): the
   sandbox turns them off, and the page doesn't know who is looking at it. Never make a sign-in
   form.
4. **Match the site's look by linking `/theme.css`**:
   `<link rel="stylesheet" href="/theme.css">`. It sets these CSS variables, and follows the
   visitor's light or dark setting: `--text`, `--muted`, `--background`, `--surface`, `--border`,
   `--link`, `--focus`, `--problem`, `--done`, `--important`, `--button`, `--button-text`,
   `--font-body`, `--font-display`, `--corner-radius`, `--corner-radius-sm`, `--corner-pill`.
   Use them with a fallback, like `color: var(--text, #1d1d1f)`.
5. **Forms may only send to an `https://` address of another service** (a form service the owner
   chose). Bottleship itself doesn't receive a page's forms.
6. **Videos and maps from other sites**: an `<iframe>` from another site only shows once the
   owner allows that site in Bottleship, and then it waits until the visitor clicks it. Prefer a
   plain link to the video or map.
7. **Make it work for everyone**:
   - `<html lang="…">`, one `<h1>`, headings in order, and real buttons and links.
   - Text that is easy to read against its background (contrast at least 4.5 to 1).
   - A description (`alt`) on every picture that means something; `alt=""` on decoration.
   - Everything works with the keyboard alone, with a visible focus outline.
   - Animation stops for people who ask for less motion (`prefers-reduced-motion`).
   - It fits a phone's screen (`<meta name="viewport" content="width=device-width, initial-scale=1">`).
8. **For the site's front page (its own Home)**, either link signing in to `/login` with
   `target="_top"`, so it opens the whole window, or put
   `<bottleship-sign-in place="center"></bottleship-sign-in>` in the page: Bottleship then shows its
   own sign-in box over the page to visitors (`place` can be `center`, `start` or `end`). Never make
   a sign-in form yourself. Pictures at `/home-backdrops/1` to `/home-backdrops/6` are artwork from
   the owner's media libraries, if the owner chose some; they may be missing, so set a background
   colour too.
9. **Showing live data from a table.** If the owner keeps a table in Bottleship (events, opening
   hours, donations), put it on the page with one tag; Bottleship fills it in when the page is
   shown, in the site's look, so the page never needs editing when the data changes:
   `<bottleship-block table="events" view="calendar"></bottleship-block>`.
   - `table` is the table's address name (lowercase, like `events`). `view` is `list` (the default),
     `cards`, `calendar` or `chart`. Other attributes are ignored.
   - Calendar: `from="start"` names the date field to place rows by (the first date field if left out).
     `until="end"` names a second date field that says when an event ends, so one that lasts several
     days is shown on each of them (without it, every event is on its first day only).
   - Chart: `chart` is `bar` (the default), `line` or `total` (one big number). `label` is the field
     to group by, and `value` is the number or money field to add up (rows are counted if left out).
   - Only tables that the owner opened to everyone are shown. For any other table, or one that
     doesn't exist, the tag is an empty element: don't rely on it showing.
   - Use the tag as it is, up to 20 per page. Style *around* it with the theme variables (spacing,
     headings, a width); don't restyle its insides or try to read its contents with script.
   - Don't copy the data into the page, and don't fetch `/data/…` yourself: the tag is the way.
10. **Write the page in the language the owner writes to you in.**

When it is ready, upload the HTML file, or the folder as a zip, in Bottleship's page editor. Files
named `AGENTS.md` with these rules are left out of the upload.
