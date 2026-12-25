# Numbers over time, and alert rules

Widgets whose app reports a count or a total (how many items are in Sonarr's queue, a download
speed) keep those numbers, so you can see them over time and get an alert when one stays too
high or too low. This replaces Prometheus, Grafana and Alertmanager for a homelab, with no query
language: everything is picked from menus.

Only admins see any of this.

## Seeing a number's history

**Settings → Dashboards**, open a dashboard, and press **History** on a widget tile. Each number
has a graph of the last 24 hours and one of the last 90 days (daily averages), with the latest,
lowest and highest values in words.

Every reading (one a minute) is kept 7 days, then a daily summary 90 days. At most 16 numbers
per tile and 200 in all are kept. A number the widget stops reporting is forgotten after 7
days; deleting the tile, or pointing it at another app or address, starts its history again.

## Alert rules

Under each number on the History page, **Add a rule**:

- **When the number is** above or below
- **Value**: a plain number, such as `50` or `2.5`. "Above 50" means more than 50; exactly 50
  is fine.
- **For at least**: 1, 5, 10, 15, 30 or 60 minutes. The alert goes when the number has been past
  the value for that long without coming back.
- **Back to normal after**: 5, 10, 15, 30 or 60 minutes. Once the alert has gone, a second one
  ("back to normal") goes when the number has been back that long.

So you get **one alert when it starts and one when it clears**, however long it lasts, and a
number that bounces around its value doesn't send a stream of alerts. A new rule starts watching
from the next reading, even if the number is already past its value.

Alerts go to the places in **Settings → Alerts** that have "a widget's number passes the
limit of one of your alert rules" ticked. New places have it ticked; places you added before
need it ticked by hand. The History page warns you
when no place has it. The alert says the tile's name, the number and its value, for example
`Sonarr queue: How many is 57, above 50 for 5 minutes`. Every place that gets these alerts
sees that, even for a tile only admins may see, so tick them only for places the right people
read.

Good to know:

- If the app stops answering, there are no readings and a rule waits: an alert that is on stays
  on until the number is back. After more than an hour without readings, a rule counts its
  minutes again from the next reading.
- At most 4 rules per number and 100 in all. At most 10 number alerts an hour go out in all;
  the tenth says so, and the rest wait: a rule whose alert was held back sends it at the first
  reading after the hour turns, if the number is still past its value (or still back). A start
  that never went out is never followed by a "back to normal".
- A rule can't be changed: delete it and add a new one. Deleting a rule while its alert is on
  sends no "back to normal".
- A rule belongs to its number: deleting the tile, pointing it at another app or address, or the
  number being forgotten removes its rules too. When only the app's integration file is updated
  (same app, same address), rules move to the new file's number of the same name. If a rule goes
  this way while its alert is on, a last alert says the number is no longer watched.
- Co-Admins may add and delete rules. When a Co-Admin deletes one the Admin made, the Admin gets
  the "A Co-Admin changed something of yours" alert. Every add and delete is in Settings,
  Activity.

## Graphs from Prometheus and Grafana (0.0.6)

**Status → Graphs** draws two kinds of graph. **Bottleship's readings** are the numbers above.
**+ New graph** asks a Prometheus or Grafana you connected under **Settings → Apps**:

- **What to draw** is a Prometheus query (PromQL). **Pick from the names it has** lists every name
  with what it means; a counter is drawn as how fast it climbs. From Grafana you can also pick a
  panel of a dashboard, whatever data source it reads. Its variables have the values the dashboard
  was saved with, and Bottleship draws lines, not Grafana's other panel types.
- **Shown as** says what the numbers are, for the scale and the table.
- Up to 12 lines are drawn: the ones with the highest averages. Past six, colours repeat, dashed.
- **Save this graph** keeps the question, not the numbers. **Put it on a dashboard** adds a Graph
  item, for admins only until you change that. While a saved graph is on a dashboard, Bottleship
  asks again every minute for the last hour, every 3 minutes for 12 hours and every 6 for 24 hours,
  and keeps only the last answer. It asks each app at most four questions at a time, and one that
  failed waits as long before it is asked again.
- **Changing what a saved graph draws** (its query or its app) sets every dashboard item that shows
  it back to admins only, and says so. A new name, time or "Shown as" doesn't.

Only admins open the page. Saving, putting on a dashboard and removing need two-factor. Removing the
app under Settings also removes its saved graphs.
