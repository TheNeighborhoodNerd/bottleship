//! Extra words people might type when looking for a settings page (#524
//! task 7): "own design" finds Homepage, "uptime" finds Status checks. Kept
//! out of the page files so it can be plain lower-case words. Every settings
//! link must have some, and a test checks it.

use crate::web::text::Text;

/// Words, lower case, separated by commas, that also find this settings page.
pub fn extra_words(link: Text) -> Option<&'static str> {
    Some(match link {
        Text::AdminSiteDetailsLink => "name,title,domain,subdomain,address,site",
        Text::AdminLandingLink => {
            "homepage,home page,start page,front page,own design,custom html,html,ai,upload,landing,mode,prebuilt,build your own,welcome,sign-in page,pictures,backdrops"
        }
        Text::AdminDashboardsLink => "board,boards,widgets,tiles,home screen,grid",
        Text::AdminPagesLink => {
            "page,html,markdown,write,editor,ai,ai instructions,agents,custom html,own design,upload html"
        }
        Text::AdminLookLink => {
            "theme,dark,light,colours,colors,font,design,appearance,style,look,branding,logo,icon,favicon,name,tagline,title,header,theme template"
        }
        Text::AdminAnnouncementsLink => "notice,banner,news,message,motd,announce",
        Text::AdminRedirectsLink => "redirect,forward,short link,shortlink,301,302,alias",
        Text::AdminMessagesLink => "contact,inbox,form,mail,messages",
        Text::AdminCollectionsLink => {
            "table,tables,database,spreadsheet,form,airtable,baserow,donations,gallery,calendar,chart"
        }
        Text::AdminSearchLink => "search engine,seo,robots,google,index,sitemap,crawler",
        Text::AdminUsersLink => "people,accounts,members,rank,admin,co-admin,password,role,groups",
        Text::AdminInvitesLink => {
            "invite,invites,invitation,signup,sign up,join,register,onboarding,wizarr,welcome,join pages,steps,code,qr,members"
        }
        Text::AdminReportsLink => "report,problem,bug,feedback,complaint",
        Text::AdminAppAccessLink => "gate,who can open,permissions,access,private,public,allow",
        Text::AdminLoginsLink => {
            "sso,oidc,single sign-on,authentik,keycloak,pocket id,passkey,openid,login,sign in,social"
        }
        Text::AdminCaddyLink => {
            "caddy,reverse proxy,https,tls,certificate,domain,port,trusted,traefik,nginx"
        }
        Text::AdminCloudflareLink => "tunnel,cloudflared,dns,cdn,zero trust,online",
        Text::AdminNetworkLink => {
            "network,networks,devices,lan,scan,unifi,router,switch,nmap,rack,ip,ping"
        }
        Text::AdminConnectionsLink => {
            "app,apps,app connections,jellyfin,plex,sonarr,radarr,tautulli,pi-hole,adguard,api,api key,integration,integrations,widget,connect,link"
        }
        Text::AdminUptimeLink => {
            "uptime,status,monitor,monitoring,ping,down,up,check,health,status page,alert"
        }
        Text::AdminMachinesLink => {
            "ghostship,host,hosts,machine,machines,server,servers,computer,pairing,cpu,memory,disk,temperature,agent"
        }
        Text::AdminContainersLink => {
            "docker,podman,container,containers,compose,logs,restart,image,stacks,stack,quadlet,deploy,convert"
        }
        Text::AdminSecurityLink => "suricata,intrusion,ids,ips,firewall,attack,break-in",
        Text::AdminMailLink => "email,smtp,gmail,send,mail server,outgoing,password reset",
        Text::AdminImportLink => {
            "homarr,organizr,homepage,heimdall,portainer,dozzle,scanopy,uptime kuma,jellyfin,plex,users,people,stacks,alerts,devices,migrate,migration,restore,bring over"
        }
        Text::AdminSettingsLink => {
            "time zone,timezone,description,updates,version,optional,extras,prometheus,metrics,git,contact,activity log,icons"
        }
        Text::AdminMenuLink => {
            "sidebar,menu,your menu,menu bar,top bar,top,side,order,navigation,hide,items"
        }
        Text::AdminPluginsLink => "plugin,extension,library,wasm,add-on,addon",
        Text::AdminTokensLink => "token,tokens,tolkiens,api,key,access token,bearer,script",
        Text::AdminBackupsLink => "backup,restore,export,download,schedule,passphrase,snapshot",
        Text::AdminNotificationsLink => {
            "alerts,notify,email,push,ntfy,gotify,webhook,discord,slack,telegram"
        }
        Text::AdminActivityLink => "log,audit,history,who did,sign-ins,events",
        Text::AdminVisitsLink => {
            "visitors,analytics,stats,plausible,traffic,views,funnel,funnels,counted links,donations,privacy,tracking"
        }
        Text::AdminMaintenanceLink => "maintenance,back soon,offline,pause,down for work",
        _ => return None,
    })
}

#[cfg(test)]
#[allow(clippy::panic)]
mod tests {
    use super::*;
    use crate::web::pages::common::{ADMIN_NAV, SITE_NAV};

    #[test]
    fn every_settings_page_has_words_people_might_type() {
        let all = SITE_NAV.iter().map(|(_, text, _)| *text).chain(
            ADMIN_NAV
                .iter()
                .flat_map(|(_, links)| links.iter().map(|(_, text, _)| *text)),
        );
        for text in all {
            let words = extra_words(text).unwrap_or_else(|| panic!("no extra words for {text:?}"));
            assert!(words.split(',').count() >= 3, "{text:?}");
        }
    }

    #[test]
    fn homepage_is_found_by_the_words_people_use() {
        let words = extra_words(Text::AdminLandingLink).unwrap_or_default();
        for wanted in ["html", "own design", "ai"] {
            assert!(words.split(',').any(|w| w == wanted), "{wanted}");
        }
        assert!(
            extra_words(Text::AdminUptimeLink)
                .unwrap_or_default()
                .contains("uptime")
        );
    }
}
