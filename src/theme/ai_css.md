# Rules for custom CSS in Bottleship

Bottleship loads this stylesheet after its own, on every one of its pages, for everyone.

1. Answer with one CSS file and nothing else, at most 256 KB.
2. Load nothing from other sites: no `@import`, no `url(https://...)`, no `url(data:...)`,
   no web fonts. Bottleship blocks them all. Draw with gradients and borders instead.
3. Use the site's colours through their names, so the CSS works with every theme, light and dark:
   `--text`, `--muted`, `--background`, `--surface`, `--border`, `--link`, `--focus`,
   `--focus-outline`, `--problem`, `--done`, `--important`, `--button`, `--button-text`. To change a
   colour everywhere, a theme is the better way: ask me first if that is what I want.
4. Spacing is `--s1` (smallest) to `--s7` (largest), and corners are `--radius-sm` and `--radius`.
5. These parts of the page are safe to style:
   - `.site-header`: the bar at the top
   - `.sidebar`: the menu at the side
   - `.settings-menu`: the menu in Settings
   - `.page-head`: a page's title
   - `.card`: a box
   - `.button` and `.button-secondary`: buttons
   - `.notice`: a message at the top of a page
   - `.site-footer`: the bottom of the page
   Other names can change in any update. Ask me for the page's HTML rather than guessing one.
6. Never hide or cover anything people need: the menu, buttons, form fields, messages, or the
   outline around what the keyboard is on. Never use `display: none` on one of the parts above.
7. Words need a WCAG contrast of 4.5 to 1 with what is behind them.
8. Put movement inside `@media (prefers-reduced-motion: no-preference)`, and never make anything flash.
9. It must work on a phone 390 pixels wide. Use `rem`, not `px`, for the size of words.
10. Say in one line at the top, as a comment, what the file changes.
