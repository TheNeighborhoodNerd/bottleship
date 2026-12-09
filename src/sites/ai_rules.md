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
9. **Write the page in the language the owner writes to you in.**

When it is ready, upload the HTML file, or the folder as a zip, in Bottleship's page editor. Files
named `AGENTS.md` with these rules are left out of the upload.
