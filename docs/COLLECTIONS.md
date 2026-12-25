# Collections

A **collection** is a small table you fill in, like each month's donations or your opening
hours. It shows on your pages, on your subdomains and to a site's own scripts, and changes there as
soon as you save a row. Nothing to edit in any file.

## Your goals page, step by step

1. **Settings → Plugins → See the library**: get **Goals**, then switch it on.
2. **Settings → Tables**: name it "Donations", choose **Goal**, press **Make the collection**.
3. On its settings page, set **Who can see it** to **Everyone** and save.
4. **Edit its rows**: add a row per month (or per goal): a name, the goal, how much is raised,
   and a note. Tick **Put it at the top** for the newest month.
5. On a page (Pages → your page), put this line on its own:

   ```
   {{block donations}}
   ```

   The page now shows a progress bar for each row: "$120.50 of $300.00 (40%)". Change a row, and
   the page shows the new numbers at once.

## Kinds of collection

- **From a plugin** (like Goals): it comes with its fields and the way it is shown (a progress
  bar, a list, a single value or cards). The fields its plugin draws can't be removed; you can add
  more. While its plugin is switched off, the table is kept but pages show nothing in its place.
- **Plain table**: you add the fields yourself, and pages show it as a list.

Fields hold text (up to 500 characters), a number, money, a date, a link or yes/no. Each field has
a short name (`raised`) made from its label when you add it; it never changes, so renaming
nothing breaks a page. Up to 20 fields, 1,000 rows and 50 collections.

## Choices, long text and required fields

Besides text, number, money, date, link and yes/no, a field can be:

- **Choice from a list**: you write the choices (2 to 30, one on each line, up to 60 letters
  each). Rows pick one from a list. A choice you later take away stays on the rows that already
  have it.
- **Long text**: up to 5,000 letters, with line breaks, in a bigger box.

Tick **Must be filled in** when you add a field and a row can't be saved without it.
(A yes/no field never needs filling in: "no" is an answer.) Fields from a plugin can't be choices
yet.

## Searching, sorting and spreadsheets

On a table's rows page you can search every field, show only one choice or yes/no answer, and
click a heading to sort (up, down, then back to your own order). While you do, the Move buttons
are hidden, because the order on screen isn't your order.

**Download as a spreadsheet (CSV)** gives the rows as a file. On a table's settings page, **Add the
rows** reads a CSV file: the first line is the field names (any order, extra columns ignored). The
cells may have `,` or `;` between them; in a file with `;`, amounts and numbers may be written
`1.234,56`. A number that could mean two things (`1,234` in such a file) is refused. The
rows go after the ones already there, up to 1,000 rows and 1 MB. **If any row is refused, none are
added**, and the page says which line and why. Text that starts with `=`, `+`, `-` or `@` is
marked with a `'` in front in a download so a spreadsheet program never runs it as a formula; our
own files are read back without it.

## Who can see it, who can change it

- **Who can see it** is the same choice as for pages: everyone, signed in, a rank and above,
  groups, or admins only (where every new collection starts).
- **Who can change its rows**: admins always; you can add a rank and above, or groups (never
  people who aren't signed in). They must also be among the people who can see it. They find it on their account page under "Collections you can
  change", and can add, change, reorder and delete rows and put back old versions. Only admins
  change the settings and fields or delete it, after confirming it's them.
- Each row keeps its last 20 versions: open a row to see them and **Put this version back**.
- The activity log shows who changed which collection, but never the values.

## On a subdomain

In any `.html` file of a subdomain (up to 2 MB), these are filled in as the page is sent:

| Placeholder | Becomes |
|---|---|
| `{{bs:donations.raised}}` | that field of the first row: `$120.50` |
| `{{bs:donations.raised.total}}` | a money or number field added up over every row |
| `{{bs:donations.percent}}` | the first row's progress, a whole number (Goals and other progress bars) |

A placeholder is filled only for a collection that **everyone who may open the site may also see**:
the collection is open to everyone, or its access is the same as the site's. An **admins-only**
collection is never filled in, not even on a site for admins. It is decided by the site, never by the one visitor: whoever can put a page on a site
(an upload, a git push) could otherwise read, through an admin who opens that page, what only
admins may see. Anything else, a collection that doesn't exist, and a collection whose plugin is
switched off, becomes **empty**, so it reveals nothing. (A collection set to "signed-in people"
fills only a site for signed-in people, not one for a single group or rank; give the collection
that group, or open it to everyone.) Values are made safe for HTML. Pages with placeholders are
never kept by caches, and a private site's page that is filled stays "no-store".

**Where to put them:** in the page's text, or in a quoted attribute like `title="…"` or
`alt="…"`. A **link** field may go in `href="…"` (only links that page text allows are filled in).
Never put a placeholder inside `<script>`, `<style>`, `style="…"`, `src="…"` or an `on…`
attribute: someone allowed to change rows could then change what the page does. For scripts, use
the JSON address below instead. At most 1,000 placeholders are filled on one page.

## For a site's own scripts

`/data/donations.json` gives a collection that **everyone** can see (anything else, and a
collection whose plugin is switched off, is "not found"), for scripts on any site:

```json
{"name": "Donations", "currency": "$",
 "fields": [{"key": "name", "label": "Name", "kind": "text"}, ...],
 "rows": [{"name": "May", "goal": "300.00", "raised": "120.50", "note": null}]}
```

Money comes as text with two decimals, so scripts get no rounding errors.

## Making a kind of collection in a plugin

A plugin's `collections/<key>.json` (see [PLUGINS.md](PLUGINS.md)):

```json
{
  "name": "Goal",
  "description": "A progress bar.",
  "fields": [
    {"key": "name", "label": "Name", "kind": "text"},
    {"key": "goal", "label": "Goal", "kind": "money"},
    {"key": "raised", "label": "Raised", "kind": "money"}
  ],
  "block": {"progress": {"value": "raised", "max": "goal", "title": "name"}}
}
```

- `kind` is `text`, `number`, `money`, `date`, `link` or `yes_no`.
- `block` is one of:
  - `{"progress": {"value": …, "max": …, "title": …, "note": …, "rows": "all" | "first"}}` (value
    and max are money or number fields);
  - `{"list": {"fields": [...], "style": "list" | "table"}}`;
  - `{"value": {"field": …}}`;
  - `{"cards": {"title": …, "text": …, "link": …}}` (link is a link field).
- Bottleship draws the block itself; the plugin's `style.css` can restyle it through the classes
  `bs-block-progress` (and `-list`, `-value`, `-cards`) and `bs-plugin-<plugin key>`.

The Goals plugin in the official library's source (`library/goals/`) is a worked example.


## Showing a table on a page (views)

A table can be shown live on any page, as a **list**, **cards**, a **calendar** or a **chart**. Every table's page has a **Show on a page** box with the exact line and tag to copy for each view it can have.

- **A simple page:** one line on its own, `{{block events calendar}}`. Plain `{{block events}}` keeps the old look. Options: `from=start` (which date field places the rows), `until=end` (a second date field that says when an event ends, so one that lasts days is on each of them), and for a chart `bar`, `line` or `total`, `label=month` (what to group by) and `value=amount` (what to add up; rows are counted if left out). Someone who may not see the table sees nothing, and neither does anyone while the table's plugin is switched off. An admin who names a field the table doesn't have sees a short note.
- **An own HTML page or site:** one tag, `<bottleship-block table="events" view="calendar"></bottleship-block>`. It is filled in when the page is shown, in the site's look. Only tables **open to everyone** (and whose plugin, if any, is on) are filled in; any other table, or one that doesn't exist, is an empty element. At most 20 tags a page, and the tables drawn into one page may add up to 4 MB; a list or cards draw a table's first 300 rows. A tag longer than 4,000 characters is no tag. A tag inside a comment, a script or a style is left alone, and the rest of the page is sent exactly as it was. Unknown attributes are ignored.
- **The calendar** moves by month with plain links (no script) and, on a phone and for screen readers, lists the days that have something. Today is marked by an outline and a word, not only colour. A row with no date is left out and counted.
- **The chart** is drawn as a picture with the same numbers in a table for screen readers. At most 30 bars; the smallest are added into **Other**. A value below zero is drawn to the left of the zero line.
- **Times and several days:** a date can have a time, typed in the box under it. For an event that lasts days, add a second date field (for example **Ends**), then use `until=ends` or pick it under **Ends on** on the table's calendar.

### Ready-made tables

Settings, Tables offers **Events** (name, date, place, details), **Goals** (goal, target, raised) and **Opening hours** (day, opens, closes). Each makes a plain table with those fields, open to admins only until you change that. Making one twice gives **Events 2**. The Goals plugin's own tables stay as they are.
