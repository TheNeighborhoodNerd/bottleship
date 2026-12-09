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

A placeholder for a collection the visitor may not see, or for one that doesn't exist, becomes
**empty**, so it reveals nothing. Values are made safe for HTML. Pages with placeholders are
never kept by caches.

**Where to put them:** in the page's text, or in a quoted attribute like `title="…"` or
`alt="…"`. A **link** field may go in `href="…"` (only links that page text allows are filled in).
Never put a placeholder inside `<script>`, `<style>`, `style="…"`, `src="…"` or an `on…`
attribute: someone allowed to change rows could then change what the page does. For scripts, use
the JSON address below instead. At most 1,000 placeholders are filled on one page.

## For a site's own scripts

`/data/donations.json` gives a collection that **everyone** can see (anything else is "not
found"), for scripts on any site:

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
