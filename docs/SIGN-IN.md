# What each app is signed in to with

The boxes Bottleship's forms show for each app, and where that was read: the app's own
documentation or source. An app's file says it in `ask` (see [INTEGRATIONS.md](INTEGRATIONS.md)).
"Not checked" means the source could not be opened, so the boxes are as Bottleship had them.

| App | Boxes | Another way | Read in |
|---|---|---|---|
| AdGuard Home | User name and Password |  | <https://cdn.jsdelivr.net/gh/AdguardTeam/AdGuardHome@master/openapi/README.md> |
| Air quality (Open-Meteo) | Place |  | <https://open-meteo.com/en/docs/air-quality-api> |
| Archive Team Warrior | User name and Password (only if the app is set to ask) |  | <https://raw.githubusercontent.com/ArchiveTeam/seesaw-kit/development/seesaw/warrior.py> <https://raw.githubusercontent.com/ArchiveTeam/seesaw-kit/development/seesaw/web.py> |
| Audiobookshelf | API key |  | <https://raw.githubusercontent.com/advplyr/audiobookshelf/v2.26.0/client/strings/en-us.json> <https://raw.githubusercontent.com/advplyr/audiobookshelf/master/server/controllers/UserController.js> |
| Bazarr | API key |  | <https://raw.githubusercontent.com/morpheus65535/bazarr/master/frontend/src/pages/Settings/General/index.tsx> <https://raw.githubusercontent.com/morpheus65535/bazarr/master/bazarr/api/utils.py> |
| Bookshelf | API key |  | <https://raw.githubusercontent.com/pennydreadful/bookshelf/develop/frontend/src/Settings/General/SecuritySettings.js> <https://raw.githubusercontent.com/pennydreadful/bookshelf/develop/src/NzbDrone.Core/Localization/Core/en.json> |
| Coolify | API token |  | <https://raw.githubusercontent.com/coollabsio/coolify/v4.x/resources/views/components/navbar.blade.php> <https://raw.githubusercontent.com/coollabsio/coolify/v4.x/resources/views/livewire/security/api-tokens.blade.php> |
| Dockhand | none |  | <https://cdn.jsdelivr.net/gh/Finsys/dockhand@main/src/routes/metrics/+server.ts> |
| Emby | none |  | <https://dev.emby.media/doc/restapi/API-Key-Authentication.html> |
| EverShop | Email and Password |  | <https://cdn.jsdelivr.net/gh/evershopcommerce/evershop@dev/packages/evershop/src/modules/auth/api/getUserToken/route.json> <https://cdn.jsdelivr.net/gh/evershopcommerce/evershop@dev/packages/evershop/src/modules/auth/api/getUserToken/payloadSchema.json> |
| Forgejo or Gitea | Metrics token (only if the app is set to ask) |  | <https://cdn.jsdelivr.net/gh/go-gitea/gitea@main/custom/conf/app.example.ini> |
| FreshRSS | User name and API password |  | <https://cdn.jsdelivr.net/gh/FreshRSS/FreshRSS@edge/docs/en/users/06_Mobile_access.md> <https://cdn.jsdelivr.net/gh/FreshRSS/FreshRSS@edge/app/i18n/en/conf.php> |
| Frigate | User name and Password |  | <https://raw.githubusercontent.com/blakeblackshear/frigate/dev/web/public/locales/en/components/auth.json> <https://raw.githubusercontent.com/blakeblackshear/frigate/dev/docs/docs/configuration/authentication.md> |
| GeoMetrikks | API key |  | <https://geometrikks.dev/docs/features/authentication/api-keys/> |
| Glances | User name and Password (only if the app is set to ask) |  | <https://glances.readthedocs.io/en/latest/api/restful.html> <https://raw.githubusercontent.com/nicolargo/glances/v4.5.0/docs/api/restful.rst> |
| Gluetun (VPN) | API key | User name and Password | <https://raw.githubusercontent.com/qdm12/gluetun-wiki/main/setup/advanced/control-server.md> <https://raw.githubusercontent.com/qdm12/gluetun/v3.41.0/internal/server/middlewares/auth/settings.go> |
| Grafana | Service account token | User name and Password | <https://raw.githubusercontent.com/grafana/grafana/main/docs/sources/developer-resources/api-reference/http-api/authentication.md> |
| Grimoire | none |  | <https://cdn.jsdelivr.net/gh/goniszewski/grimoire@main/README.md> |
| Home Assistant | none |  | <https://raw.githubusercontent.com/home-assistant/home-assistant.io/current/source/_integrations/prometheus.markdown> <https://raw.githubusercontent.com/home-assistant/frontend/dev/src/translations/en.json> |
| Immich | API key |  | <https://raw.githubusercontent.com/immich-app/immich/main/server/src/controllers/server.controller.ts> <https://raw.githubusercontent.com/immich-app/immich/main/i18n/en.json> |
| Invoice Ninja | API token |  | <https://raw.githubusercontent.com/invoiceninja/invoiceninja/v5-stable/lang/en/texts.php> <https://raw.githubusercontent.com/invoiceninja/ui/develop/src/pages/settings/account-management/component/Integrations.tsx> |
| Jellyfin | API key |  | <https://raw.githubusercontent.com/jellyfin/jellyfin-web/master/src/apps/dashboard/components/drawer/sections/AdvancedDrawerSection.tsx> <https://raw.githubusercontent.com/jellyfin/jellyfin/master/Jellyfin.Server.Implementations/Security/AuthorizationContext.cs> |
| Jellystat | none |  | <https://raw.githubusercontent.com/CyferShepard/Jellystat/HEAD/public/locales/en-GB/translation.json> <https://raw.githubusercontent.com/CyferShepard/Jellystat/main/backend/server.js> |
| Kapowarr | API key |  | <https://raw.githubusercontent.com/Casvt/Kapowarr/main/frontend/templates/settings_general.html> <https://raw.githubusercontent.com/Casvt/Kapowarr/main/frontend/api.py> |
| Komga | API key | User name and Password | <https://raw.githubusercontent.com/gotson/komga/master/CHANGELOG.md> <https://raw.githubusercontent.com/gotson/komga/master/komga-webui/src/router.ts> |
| Latest release (GitHub) | Repository |  | <https://docs.github.com/en/rest/releases/releases?apiVersion=2022-11-28#get-the-latest-release> |
| Lidarr | API key |  | <https://raw.githubusercontent.com/Lidarr/Lidarr/develop/src/NzbDrone.Core/Localization/Core/en.json> |
| Listenarr | API key (only if the app is set to ask) |  | <https://raw.githubusercontent.com/Listenarrs/Listenarr/HEAD/fe/src/components/settings/AuthenticationSection.vue> <https://raw.githubusercontent.com/Listenarrs/Listenarr/HEAD/listenarr.domain/Configuration/StartupConfig.cs> |
| llama.cpp | API key (only if the app is set to ask) |  | <https://raw.githubusercontent.com/ggml-org/llama.cpp/master/tools/server/README.md> <https://raw.githubusercontent.com/ggml-org/llama.cpp/master/tools/server/server-http.cpp> |
| Logchef | Service token |  | <https://cdn.jsdelivr.net/gh/mr-karan/logchef@main/frontend/src/router/index.ts> <https://cdn.jsdelivr.net/gh/mr-karan/logchef@main/frontend/src/views/access/service-accounts/ServiceTokens.vue> |
| Mastodon | Access token (only if the app is set to ask) |  | <https://cdn.jsdelivr.net/gh/mastodon/mastodon@main/app/controllers/api/v2/instances_controller.rb> |
| Mastodon (with admin reads) | Access token |  | <https://cdn.jsdelivr.net/gh/mastodon/mastodon@main/config/locales/en.yml> <https://raw.githubusercontent.com/mastodon/documentation/main/content/en/client/token.md> |
| Matomo | Auth token |  | <https://cdn.jsdelivr.net/gh/matomo-org/matomo@5.x-dev/plugins/UsersManager/lang/en.json> |
| Matrix (Synapse) | Access token |  | <https://cdn.jsdelivr.net/gh/element-hq/synapse@develop/docs/usage/administration/admin_api/README.md> <https://cdn.jsdelivr.net/gh/element-hq/synapse@develop/docs/usage/administration/admin_faq.md> |
| Matrix (Tuwunel) | Access token |  | <https://cdn.jsdelivr.net/gh/matrix-construct/tuwunel@main/docs/development/compliance/synapse-admin.md> |
| MikroTik | User name and Password |  | <https://manual.mikrotik.com/docs/developer-guides/rest-api/> |
| Minecraft server (mcsrvstat.us) | Server address |  | <https://api.mcsrvstat.us/> |
| Netdata | none |  | <https://raw.githubusercontent.com/netdata/netdata/master/docs/netdata-agent/securing-netdata-agents.md> |
| News feed (RSS or Atom) | none |  | Not checked. <https://www.rssboard.org/rss-specification> |
| Nextcloud | User name and Password |  | <https://cdn.jsdelivr.net/gh/nextcloud/serverinfo@master/lib/Controller/ApiController.php> <https://raw.githubusercontent.com/nextcloud/documentation/master/user_manual/session_management.rst> |
| Nextcloud (server info token) | Token |  | <https://cdn.jsdelivr.net/gh/nextcloud/serverinfo@master/lib/Controller/ApiController.php> <https://cdn.jsdelivr.net/gh/nextcloud/serverinfo@master/l10n/en_GB.js> |
| Nextcloud Calendar | User name and App password |  | <https://raw.githubusercontent.com/nextcloud/documentation/master/user_manual/session_management.rst> |
| NZBGet | Restricted user name and Restricted user password |  | <https://raw.githubusercontent.com/nzbgetcom/nzbget/develop/nzbget.conf> |
| OctoPrint | Application key |  | <https://raw.githubusercontent.com/OctoPrint/OctoPrint/HEAD/docs/api/general.rst> <https://raw.githubusercontent.com/OctoPrint/OctoPrint/HEAD/src/octoprint/plugins/appkeys/templates/appkeys_usersettings.jinja2> |
| Ollama | none |  | <https://raw.githubusercontent.com/ollama/ollama/main/docs/api/authentication.mdx> |
| OpenWrt | User name and Password |  | <https://cdn.jsdelivr.net/gh/openwrt/rpcd@master/session.c> |
| OPNsense | API key and API secret |  | <https://cdn.jsdelivr.net/gh/opnsense/docs@master/source/development/how-tos/api.rst> |
| Paperless-ngx | API token | User name and Password | <https://raw.githubusercontent.com/paperless-ngx/paperless-ngx/dev/docs/api.md> <https://raw.githubusercontent.com/paperless-ngx/paperless-ngx/dev/src-ui/src/app/components/common/profile-edit-dialog/profile-edit-dialog.component.html> |
| PatchMon | Token key and Token secret |  | <https://patchmon.net/docs/patchmon-api-integrations-guide/gethomepage-dashboard-card> |
| PeaNUT (UPS) | User name and Password |  | <https://raw.githubusercontent.com/Brandawg93/PeaNUT/main/README.md> <https://raw.githubusercontent.com/Brandawg93/PeaNUT/main/src/auth.config.ts> |
| PeerTube | User name and Password (only if the app is set to ask) |  | <https://raw.githubusercontent.com/Chocobozzz/PeerTube/develop/support/doc/api/openapi.yaml> |
| pfSense | API key | User name and Password | <https://cdn.jsdelivr.net/gh/pfrest/pfSense-pkg-RESTAPI@master/docs/AUTHENTICATION_AND_AUTHORIZATION.md> <https://cdn.jsdelivr.net/gh/pfrest/pfSense-pkg-RESTAPI@master/pfSense-pkg-RESTAPI/files/usr/local/pkg/RESTAPI/Models/RESTAPISettings.inc> |
| Pi-hole | Password |  | <https://raw.githubusercontent.com/pi-hole/docs/master/docs/api/auth.md> <https://raw.githubusercontent.com/pi-hole/web/master/settings-api.lp> |
| Plex | X-Plex-Token |  | Not checked. <https://developer.plex.tv/pms/> <https://support.plex.tv/articles/204059436-finding-an-authentication-token-x-plex-token/> |
| Prometheus | User name and Password (only if the app is set to ask) |  | <https://raw.githubusercontent.com/prometheus/prometheus/main/docs/configuration/https.md> |
| Prowlarr | API key |  | <https://raw.githubusercontent.com/Prowlarr/Prowlarr/develop/src/NzbDrone.Core/Localization/Core/en.json> |
| Proxmox VE | Token ID and Secret |  | <https://cdn.jsdelivr.net/gh/proxmox/pve-docs@master/pveum.adoc> <https://cdn.jsdelivr.net/gh/proxmox/pve-manager@master/www/manager6/dc/TokenView.js> |
| Public transport timetable (search.ch) | Stop or station |  | <https://search.ch/timetable/api/help.en.html> |
| qBittorrent | API key | User name and Password | <https://raw.githubusercontent.com/qbittorrent/qBittorrent/release-5.2.0/src/webui/www/private/views/preferences.html> <https://raw.githubusercontent.com/qbittorrent/qBittorrent/master/Changelog> |
| Radarr | API key |  | <https://raw.githubusercontent.com/Radarr/Radarr/develop/src/NzbDrone.Core/Localization/Core/en.json> |
| ReCasaOS | Token |  | <https://cdn.jsdelivr.net/gh/ReCasaOS/ReCasaOS-MCP@main/README.md> |
| SABnzbd | API key |  | <https://raw.githubusercontent.com/sabnzbd/sabnzbd/develop/sabnzbd/skintext.py> <https://raw.githubusercontent.com/sabnzbd/sabnzbd/develop/sabnzbd/api.py> |
| Seerr | API key |  | <https://raw.githubusercontent.com/seerr-team/seerr/develop/src/components/Settings/SettingsMain/index.tsx> <https://raw.githubusercontent.com/seerr-team/seerr/develop/seerr-api.yml> |
| Sonarr | API key |  | <https://raw.githubusercontent.com/Sonarr/Sonarr/develop/src/NzbDrone.Core/Localization/Core/en.json> <https://raw.githubusercontent.com/Sonarr/Sonarr/develop/src/Sonarr.Http/Authentication/AuthenticationBuilderExtensions.cs> |
| Speedtest Tracker | API token |  | <https://raw.githubusercontent.com/alexjustesen/speedtest-tracker/HEAD/lang/en/api_tokens.php> <https://raw.githubusercontent.com/alexjustesen/speedtest-tracker/HEAD/app/Http/Controllers/Api/V1/ResultsController.php> |
| Sportarr | API key |  | <https://raw.githubusercontent.com/Sportarr/Sportarr/main/frontend/src/pages/settings/GeneralSettings.tsx> <https://raw.githubusercontent.com/Sportarr/Sportarr/main/src/Authentication/ApiKeyAuthenticationHandler.cs> |
| Stalwart (mail) | API key |  | <https://stalw.art/docs/auth/authentication/api-key/> |
| Stalwart (mail, locks automatically) | API key |  | <https://stalw.art/docs/auth/authentication/api-key/> |
| Stash | API key (only if the app is set to ask) |  | <https://raw.githubusercontent.com/stashapp/stash/develop/ui/v2.5/src/locales/en-GB.json> <https://raw.githubusercontent.com/stashapp/stash/develop/pkg/session/session.go> |
| Stock price (Yahoo Finance) | Stock symbol |  | Not checked. <https://cdn.jsdelivr.net/gh/ranaroussi/yfinance@main/yfinance/const.py> |
| Tautulli | none |  | <https://raw.githubusercontent.com/Tautulli/Tautulli/master/data/interfaces/default/settings.html> |
| Tdarr | API key |  | <https://docs.tdarr.io/docs/other/authentication/> <https://docs.tdarr.io/docs/api/> |
| Thingport | API token |  | <https://cdn.jsdelivr.net/gh/TautvydasDerzinskas/Thingport@main/docs/guides/api-token.md> |
| TP-Link Omada controller | Client ID and Client secret |  | <https://community.tp-link.com/en/business/kb/detail/412930> <https://support.omadanetworks.com/sa/document/139218/> |
| Traefik | User name and Password (only if the app is set to ask) |  | <https://raw.githubusercontent.com/traefik/traefik/master/docs/content/reference/install-configuration/api-dashboard.md> |
| Transmission | User name and Password (only if the app is set to ask) |  | <https://raw.githubusercontent.com/transmission/transmission/main/docs/rpc-spec.md> <https://raw.githubusercontent.com/transmission/transmission/main/qt/PrefsDialog.ui> |
| Umami | API key |  | <https://cdn.jsdelivr.net/gh/umami-software/docs@master/content/docs/api/authentication.mdx> <https://raw.githubusercontent.com/umami-software/umami/v3.4.0/src/lib/api-key.ts> |
| UniFi Network | User name and Password |  | Not checked. <https://raw.githubusercontent.com/unpoller/unifi/master/unifi.go> <https://raw.githubusercontent.com/unpoller/unifi/master/types.go> |
| UniFi OS console (Dream Machine, Cloud Gateway) | API key |  | Not checked. <https://help.ui.com/hc/en-us/articles/30076656117655-Getting-Started-with-the-Official-UniFi-API> <https://raw.githubusercontent.com/unpoller/unifi/master/unifi.go> |
| Vaultwarden | Admin token |  | <https://cdn.jsdelivr.net/gh/dani-garcia/vaultwarden@main/src/static/templates/admin/login.hbs> <https://cdn.jsdelivr.net/gh/dani-garcia/vaultwarden@main/.env.template> |
| Warpgate | API token |  | <https://cdn.jsdelivr.net/gh/warp-tech/warpgate@main/warpgate-web/src/gateway/ApiTokenManager.svelte> <https://cdn.jsdelivr.net/gh/warp-tech/warpgate@main/warpgate-web/src/gateway/CreateApiTokenModal.svelte> |
| Wazuh | User name and Password |  | <https://cdn.jsdelivr.net/gh/wazuh/wazuh-documentation@main/source/user-manual/api/getting-started.rst> |
| Weather (Open-Meteo) | Place |  | <https://open-meteo.com/en/docs> |
| What's up, Docker (WUD) | API token | User name and Password | <https://github.com/getwud/wud/releases/tag/9.0.0> <http://getwud.app/docs/configuration/authentications/> |
| Whisparr (v2) | API key |  | <https://raw.githubusercontent.com/Whisparr/Whisparr/develop/src/NzbDrone.Core/Localization/Core/en.json> |
| Whisparr (v3) | API key |  | <https://raw.githubusercontent.com/Whisparr/Whisparr/eros/src/NzbDrone.Core/Localization/Core/en.json> |
| World Monitor | none |  | <https://cdn.jsdelivr.net/gh/koala73/worldmonitor@main/api/health.js> |
| Youtarr | API key |  | <https://raw.githubusercontent.com/dialmaster/Youtarr/HEAD/client/src/components/Configuration/sections/ApiKeysSection/CreateKeyDialog.tsx> <https://raw.githubusercontent.com/dialmaster/Youtarr/HEAD/client/src/components/Configuration/sections/ApiKeysSection.tsx> |
