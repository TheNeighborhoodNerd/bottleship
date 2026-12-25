# What other apps keep about people (data sheets)

Each line below is evidence for a sentence in an integration file's `privacy`
block. An evidence id is `2026-12-app-data-sheets#<id>`. The privacy notice
only says what is written here. An app with no entry has **no sheet**: it
stays under "This server runs other apps that may keep their own records.
Ask the admin."

## How this was done, and what is missing

Two rounds, 2026-12-13 (Jellyfin) and 2026-12-17 (the rest). For the open
source apps the app's own source was read at the commit named below; for Plex
and Emby, whose servers are not open source, only their official API
documentation. **No app was run with made-up users**, so nothing here is a
recording from a real server, and an installed version older or newer than
the commit may differ.

Line numbers are those of the commit named. "Sets no time limit" means: the
source has no job and no setting that deletes these rows by age; people with
admin rights can delete them.

## Jellyfin (read 2026-12-13, master branch)

- `jellyfin-activity-fields`: `src/Jellyfin.Database/Jellyfin.Database.Implementations/Entities/ActivityLog.cs`
  (jellyfin/jellyfin). An activity entry has a name, overview, type, the
  user's id (`UserId`, required), an item id, a time and a severity. It has
  no address field.
- `jellyfin-activity-days`: `MediaBrowser.Model/Configuration/ServerConfiguration.cs`.
  `ActivityLogRetentionDays` is `int?`, default `30`, "the number of days we
  should retain activity logs". The server's `GET /System/Configuration`
  answers it (used as `limit_read`).

Not claimed, because not confirmed: what Jellyfin keeps about playback and
watch state, device lists and session addresses.

## Sonarr (5c6c271), Radarr (517efb8), Lidarr (dd25627), Prowlarr (c7e3205)

- `sonarr-sign-in-log`, `radarr-sign-in-log`, `lidarr-sign-in-log`, `prowlarr-sign-in-log`:
  `src/<App>.Http/Authentication/AuthenticationService.cs` writes
  `Auth-Failure ip {0} username '{1}'` (Warn) and `Auth-Logout ip {0} username '{1}'`
  (Info). `RegisterAuthLogger` in `src/NzbDrone.Common/Instrumentation/NzbDroneLogger.cs`
  sends that logger to the console and the info log file, from Info up. A
  successful sign-in is written at Debug, so it is **not** kept, and is not claimed.
- `sonarr-log-size`, `radarr-log-size`, `lidarr-log-size`, `prowlarr-log-size`:
  the same file: `ArchiveAboveSize = 1.Megabytes()` and `MaxArchiveFiles`: limited
  by size and number of files, not by days. The container's own console log
  follows the host's rules and is not claimed.
- `sonarr-one-account`, `radarr-one-account`, `lidarr-one-account`, `prowlarr-one-account`:
  `src/NzbDrone.Core/Authentication/User.cs`: the sign-in account has an
  identifier, a name and a password hash; nothing links history to a person
  (`src/NzbDrone.Core/History/`).
- `prowlarr-history-fields`: `src/NzbDrone.Core/History/HistoryService.cs` lines
  181 to 185 and 203 to 204: each search is kept with `Query`, `Source` (the app)
  and `Host`, each download with `Source` and `Host`, and the date.
- `prowlarr-history-days`: `src/NzbDrone.Core/Configuration/ConfigService.cs`
  line 80, `HistoryCleanupDays`, default 30; 0 keeps everything. Not read as
  `limit_read`: the sheet also speaks of the log, which that number doesn't cover.

## Seerr (62f45d2)

- `seerr-account-fields`: `server/entity/User.ts` lines 64 to 121: email, Plex,
  Jellyfin and own names, avatar, created and updated times. Emby accounts use
  the Jellyfin fields (`server/routes/auth.ts`).
- `seerr-requests`: `server/entity/MediaRequest.ts` (`requestedBy`, `createdAt`)
  and `server/entity/Watchlist.ts` (`requestedBy`, `createdAt`).
- `seerr-issues`: `server/entity/Issue.ts` (`createdBy`, `createdAt`) and
  `server/entity/IssueComment.ts` (`user`, `message`, `createdAt`).
- `seerr-sign-in-log`: `server/routes/auth.ts` lines 147 to 212 and 471: failed
  sign-ins are logged with `ip` and the email or Jellyfin name.
- `seerr-log-days`: `server/logger.ts` line 25: `maxFiles: '7d'`.

## Tautulli (65eff2d)

- `tautulli-history-fields`: `plexpy/__init__.py` line 681, `session_history`:
  user, started, stopped, `ip_address`, player, product, platform.
- `tautulli-user-fields`: line 734, `users`: username, friendly name, email.
- `tautulli-sign-in-fields`: line 757, `user_login`: time, user, `ip_address`,
  host, `user_agent`, success.
- `tautulli-no-limit`: no setting in `plexpy/config.py` limits the history by
  age; `delete_user_history` (`plexpy/database.py` line 447) is the admin's own act.
- `tautulli-guests-off`: `plexpy/config.py` line 44: `ALLOW_GUEST_ACCESS` is 0
  unless the admin turns it on; a guest signs in with their Plex account.

## Tracearr (889c911)

- `tracearr-session-fields`: `apps/server/src/db/schema.ts`, table `sessions`
  (from line 452): the account, title, started, stopped, player, device, product.
- `tracearr-session-place`: the same table, lines 506 to 513: `ip_address`,
  city, region, country, continent, postal code, coordinates, network.
- `tracearr-user-fields`: lines 315 to 316 (`server_users`): username and email.
- `tracearr-trust-fields`: lines 215 to 216 (`users`): `aggregate_trust_score`
  and `total_violations`; README, "Trust Scores".
- `tracearr-purpose`: README, "Session Tracking" and "Automations".
- `tracearr-no-limit`: `apps/server/src/db/timescale.ts` line 2910 sets a limit
  (90 days) on `library_snapshots` only, none on `sessions`.
- `tracearr-owner-sign-in`: `apps/server/src/services/settings.ts` line 23:
  members' sign-in is off (`member: false`) unless the admin turns it on.

## Jellystat (87998e0)

- `jellystat-play-fields`: `backend/migrations/007_jf_playback_activity_table.js`:
  user id and name, client, device, item, length and time.
- `jellystat-play-address`: `backend/migrations/038_jf_playback_activity_add_stream_data_columns.js`
  line 11 and `backend/models/jf_playback_activity.js` line 47: `RemoteEndPoint`.
- `jellystat-user-fields`: `backend/migrations/008_js_users_table.js`: name,
  last sign-in, last activity.
- `jellystat-no-limit`: rows of `jf_playback_activity` are deleted only by the
  admin's own requests (`backend/routes/api.js` lines 154, 1156 and 1880).
- `jellystat-one-account`: `backend/routes/auth.js` lines 21 to 40: one name and
  password for the whole app.

## Plex (official API documentation, developer.plex.tv/pms, read 2026-12-17)

- `plex-history-fields`: "List Playback History"
  (`GET /status/sessions/history/all`): `title`, `viewedAt`, `accountID`, `deviceID`.
- `plex-history-who`: the same entry: "Admin can see all users, others can only
  see their own".
- `plex-history-days`: the entry names no limit, and none was found elsewhere
  in that documentation. The sheet says so.

Not claimed: addresses in Plex's log files (only users' forum posts say so), and
what plex.tv itself keeps (that is Plex's own privacy policy, not this server).

## Emby (official API documentation, swagger.emby.media, read 2026-12-17)

- `emby-activity-fields`: `ActivityLogEntry`: `Name`, `Overview`, `Type`, `Date`,
  `UserId`, `Severity`.
- `emby-device-fields`: `Devices.DeviceInfo`: `Name`, `AppName`, `LastUserName`,
  `DateLastActivity`.
- `emby-days`: the documentation names no limit. The sheet says so.
- `emby-accounts`: `GET /Users` lists the people with an account on the server.

Not claimed: play history and addresses, because that documentation doesn't say
they are kept.
