//! Copy-ready settings for nginx (and Nginx Proxy Manager) and Traefik
//! (roadmap step 12, f21: "bring your own proxy").
//!
//! Bottleship drives Caddy itself. For the other two it shows text to copy, built
//! from the same facts: Bottleship's domain, its websites, the apps behind its
//! sign-in, where Bottleship runs, and the key. Each proxy also names itself in
//! `X-Bottleship-Proxy`, so Bottleship reads the visitor's address the way that proxy
//! reports it (see [`crate::net::Proxy`]).
//!
//! Tested 2026-11-13 with nginx 1.28 and Traefik 3.3. Traefik can't remove
//! an app's pass cookie before the app sees it (it has no way to edit one
//! cookie out of the Cookie header), which the plan's cookie test requires;
//! its text says so. Each pass only works for its own app.
//!
//! On every gated app's address, `/.bottleship/pass` goes to Bottleship rather than
//! the app: that is where a signed-in visitor gets the app's pass.

use super::GatedApp;
use crate::web::gate::{APP_PASS_COOKIE, GATE_CHECK_PATH, GATE_CONTINUE_PATH, PASS_PATH};

/// Everything the texts need. Names and addresses are already checked
/// (letters, digits, dots, hyphens, `:` and port), the key hexadecimal.
pub struct Facts<'a> {
    pub domain: &'a str,
    pub websites: &'a [String],
    /// Apps whose whole block Bottleship would write for Caddy.
    pub apps: &'a [GatedApp],
    pub upstream: &'a str,
    pub key: &'a str,
}

/// For nginx, or Nginx Proxy Manager's "Custom Nginx Configuration".
pub fn nginx(facts: &Facts<'_>) -> String {
    let Facts {
        domain,
        upstream,
        key,
        ..
    } = facts;
    let proof = format!(
        "        proxy_set_header X-Bottleship-Proxy-Key \"{key}\";\n\
         \x20       proxy_set_header X-Bottleship-Proxy nginx;\n\
         \x20       proxy_set_header X-Bottleship-Client-Ip $remote_addr;\n\
         \x20       proxy_set_header X-Bottleship-Scheme $scheme;\n"
    );
    let mut text = format!(
        "# Bottleship's settings for nginx. Keep the key private.\n\
         # Add your own certificate lines (ssl_certificate ...) to each server.\n\
         \n\
         # Once, inside http {{ }}: the app's Cookie header without the app's\n\
         # Bottleship pass, so apps never see it.\n\
         map $http_cookie $bottleship_cookie_without_gate {{\n\
         \x20   \"~^(?<before>.*?){APP_PASS_COOKIE}=[^;]*;?\\s*(?<after>.*)$\" \"$before$after\";\n\
         \x20   default $http_cookie;\n\
         }}\n"
    );
    let site = |text: &mut String, comment: &str, name: &str| {
        text.push_str(&format!(
            "\n# {comment}\n\
             server {{\n\
             \x20   listen 443 ssl;\n\
             \x20   server_name {name};\n\
             \x20   client_max_body_size 0;\n\
             \x20   location / {{\n\
             \x20       proxy_pass http://{upstream};\n\
             \x20       proxy_set_header Host $host;\n\
             {proof}\
             \x20   }}\n\
             }}\n"
        ));
    };
    site(&mut text, "Bottleship itself", domain);
    for website in facts.websites {
        site(&mut text, "A subdomain Bottleship hosts", website);
    }
    for app in facts.apps {
        text.push_str(&format!(
            "\n# An app behind Bottleship's sign-in: {name}\n\
             server {{\n\
             \x20   listen 443 ssl;\n\
             \x20   server_name {address};\n\
             {gate}\
             {down}\
             \x20   location / {{\n\
             {check}\
             \x20       proxy_pass http://{app_upstream};\n\
             \x20       proxy_set_header Host $host;\n\
             \x20   }}\n\
             }}\n",
            name = app.comment_name,
            address = app.address,
            app_upstream = app.upstream,
            gate = nginx_gate_locations(domain, upstream, &proof),
            check = NGINX_CHECK,
            down = nginx_down_page(),
        ));
    }
    // A template, commented out, so the whole text can be used as it is.
    let template = format!(
        "{}{}# (gate)\n{NGINX_CHECK}",
        nginx_gate_locations(domain, upstream, &proof),
        nginx_down_page(),
    );
    text.push_str(
        "\n# For an app you configure yourself: put these locations in its\n\
         # server { }, and the lines after (gate) in its location / { }.\n",
    );
    for line in template.lines() {
        if line.starts_with('#') {
            text.push_str(line);
        } else {
            text.push_str("# ");
            text.push_str(line);
        }
        text.push('\n');
    }
    text
}

/// A "Back soon" page for when the app doesn't answer (nginx's own 502,
/// 503 or 504), in Bottleship's look. For an app you configure yourself, add
/// these lines to its server { }.
fn nginx_down_page() -> String {
    let page =
        crate::maintenance::down_page_html(crate::maintenance::DownPage::App).replace('"', "\\\"");
    format!(
        "\x20   error_page 502 503 504 /.bottleship-down;\n\
         \x20   location = /.bottleship-down {{\n\
         \x20       internal;\n\
         \x20       default_type text/html;\n\
         \x20       add_header Retry-After 30 always;\n\
         \x20       add_header Cache-Control no-store always;\n\
         \x20       return 503 \"{page}\";\n\
         \x20   }}\n"
    )
}

/// Inside an app's `location /`: ask Bottleship, pass on who it is, hide the gate
/// cookie.
///
/// `auth_request` throws away the check's body, so on a 403 (a refusal, or the
/// "Back soon" page) nginx would show its own plain "403 Forbidden". The
/// `error_page 403 = @bottleship_gate_page` line asks Bottleship the same
/// question again as an ordinary request and sends its answer (status, headers
/// and page) on to the visitor; `=` with no code keeps Bottleship's status.
const NGINX_CHECK: &str = "        auth_request /.bottleship-gate;\n\
     \x20       auth_request_set $bottleship_user $upstream_http_x_bottleship_user;\n\
     \x20       auth_request_set $bottleship_user_signature $upstream_http_x_bottleship_user_signature;\n\
     \x20       error_page 401 = @bottleship_sign_in;\n\
     \x20       error_page 403 = @bottleship_gate_page;\n\
     \x20       proxy_set_header X-Bottleship-User $bottleship_user;\n\
     \x20       proxy_set_header X-Bottleship-User-Signature $bottleship_user_signature;\n\
     \x20       proxy_set_header Cookie $bottleship_cookie_without_gate;\n";

fn nginx_gate_locations(domain: &str, upstream: &str, proof: &str) -> String {
    format!(
        "    location = {PASS_PATH} {{\n\
         \x20       proxy_pass http://{upstream};\n\
         \x20       proxy_set_header Host $host;\n\
         {proof}\
         \x20   }}\n\
         \x20   location = /.bottleship-gate {{\n\
         \x20       internal;\n\
         \x20       proxy_pass http://{upstream}{GATE_CHECK_PATH};\n\
         \x20       proxy_pass_request_body off;\n\
         \x20       proxy_set_header Content-Length \"\";\n\
         \x20       proxy_set_header Host $host;\n\
         \x20       proxy_set_header X-Forwarded-Uri $request_uri;\n\
         \x20       proxy_set_header X-Forwarded-Method $request_method;\n\
         {proof}\
         \x20   }}\n\
         \x20   location @bottleship_gate_page {{\n\
         \x20       rewrite ^ {GATE_CHECK_PATH} break;\n\
         \x20       proxy_pass http://{upstream};\n\
         \x20       proxy_pass_request_body off;\n\
         \x20       proxy_set_header Content-Length \"\";\n\
         \x20       proxy_set_header Host $host;\n\
         \x20       proxy_set_header X-Forwarded-Uri $request_uri;\n\
         \x20       proxy_set_header X-Forwarded-Method $request_method;\n\
         {proof}\
         \x20   }}\n\
         \x20   location @bottleship_sign_in {{\n\
         \x20       return 302 https://{domain}{GATE_CONTINUE_PATH}?to=https://$host$request_uri;\n\
         \x20   }}\n"
    )
}

/// For Traefik's file provider (a dynamic configuration file).
pub fn traefik(facts: &Facts<'_>) -> String {
    let Facts {
        domain,
        upstream,
        key,
        ..
    } = facts;
    let mut routers = String::new();
    let mut services = format!(
        "    bottleship:\n      loadBalancer:\n        servers:\n          - url: \"http://{upstream}\"\n"
    );
    let mut router = |name: &str, rule: &str, service: &str, gated: bool| {
        let middlewares = if gated {
            "[bottleship-key, bottleship-gate, bottleship-unkey]"
        } else {
            "[bottleship-key]"
        };
        routers.push_str(&format!(
            "    {name}:\n      rule: \"{rule}\"\n      service: {service}\n      middlewares: {middlewares}\n      tls: {{}}\n"
        ));
    };
    let host = |name: &str| format!("Host(`{name}`)");
    // At an app's address, Bottleship's pass path. Traefik tries longer rules
    // first, so this wins over the app's own router.
    let pass = |name: &str| format!("Host(`{name}`) && Path(`{PASS_PATH}`)");
    router("bottleship", &host(domain), "bottleship", false);
    for (n, website) in facts.websites.iter().enumerate() {
        router(
            &format!("bottleship-website-{}", n + 1),
            &host(website),
            "bottleship",
            false,
        );
    }
    for (n, app) in facts.apps.iter().enumerate() {
        let service = format!("bottleship-app-{}", n + 1);
        router(&service, &host(&app.address), &service, true);
        router(
            &format!("{service}-pass"),
            &pass(&app.address),
            "bottleship",
            false,
        );
        services.push_str(&format!(
            "    {service}:\n      loadBalancer:\n        servers:\n          - url: \"http://{}\"\n",
            app.upstream
        ));
    }
    format!(
        "# Bottleship's settings for Traefik (a file for its file provider). Keep the\n\
         # key private. Add your own certificate resolver to each tls: {{}}.\n\
         #\n\
         # Traefik has no way to show Bottleship's back-soon page when an app\n\
         # isn't answering (its errors middleware needs a page of its own\n\
         # to send to); visitors see Traefik's plain error then.\n\
         #\n\
         # Warning: Traefik can't remove an app's Bottleship pass cookie before a\n\
         # visit reaches that app, so each app behind Bottleship's sign-in can see\n\
         # its own pass. A pass only opens its own app, never another app or\n\
         # Bottleship's own pages. With Caddy or nginx, apps never see it.\n\
         #\n\
         # For an app you configure yourself, give its router:\n\
         #   middlewares: [bottleship-key@file, bottleship-gate@file, bottleship-unkey@file]\n\
         # and add a router for Bottleship's pass path at the app's address:\n\
         #   rule: \"Host(`app.example.com`) && Path(`{PASS_PATH}`)\"\n\
         #   service: bottleship@file, middlewares: [bottleship-key@file]\n\
         http:\n\
         \x20 middlewares:\n\
         \x20   bottleship-key:\n\
         \x20     headers:\n\
         \x20       customRequestHeaders:\n\
         \x20         X-Bottleship-Proxy-Key: \"{key}\"\n\
         \x20         X-Bottleship-Proxy: \"traefik\"\n\
         \x20         X-Bottleship-User: \"\"\n\
         \x20         X-Bottleship-User-Signature: \"\"\n\
         \x20   bottleship-gate:\n\
         \x20     forwardAuth:\n\
         \x20       address: \"http://{upstream}{GATE_CHECK_PATH}\"\n\
         \x20       authResponseHeaders: [\"X-Bottleship-User\", \"X-Bottleship-User-Signature\"]\n\
         \x20   bottleship-unkey:\n\
         \x20     headers:\n\
         \x20       customRequestHeaders:\n\
         \x20         X-Bottleship-Proxy-Key: \"\"\n\
         \x20         X-Bottleship-Proxy: \"\"\n\
         \x20 routers:\n\
         {routers}\
         \x20 services:\n\
         {services}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts<'a>(apps: &'a [GatedApp], websites: &'a [String]) -> Facts<'a> {
        Facts {
            domain: "example.com",
            websites,
            apps,
            upstream: "bottleship:8585",
            key: "abc123",
        }
    }

    fn jellyfin() -> Vec<GatedApp> {
        vec![GatedApp {
            comment_name: "Jellyfin".into(),
            address: "tv.example.com".into(),
            upstream: "jellyfin:8096".into(),
        }]
    }

    #[test]
    fn nginx_settings_name_the_proxy_and_strip_the_gate_cookie() {
        let apps = jellyfin();
        let text = nginx(&facts(&apps, &["blog.example.com".to_string()]));
        assert!(text.contains("server_name example.com;"));
        assert!(text.contains("server_name blog.example.com;"));
        assert!(text.contains("server_name tv.example.com;"));
        assert!(text.contains("proxy_set_header X-Bottleship-Proxy nginx;"));
        assert!(text.contains("proxy_pass http://bottleship:8585/.bottleship/gate;"));
        assert!(text.contains(
            "location = /.bottleship/pass {\n        proxy_pass http://bottleship:8585;"
        ));
        assert!(text.contains("__Host-bottleship_app_pass=[^;]*"));
        assert!(text.contains("proxy_set_header Cookie $bottleship_cookie_without_gate;"));
        // An app that isn't answering shows Bottleship's "back soon" page.
        assert!(text.contains("error_page 502 503 504 /.bottleship-down;"));
        assert!(text.contains("return 503 \"<!DOCTYPE html>"));
        assert!(text.contains("Back soon"), "the page stands alone");
        assert!(text.contains(
            "return 302 https://example.com/gate/continue?to=https://$host$request_uri;"
        ));
        // auth_request drops the check's body, so a 403 asks Bottleship again
        // and sends its page (and status) on.
        assert!(text.contains("error_page 403 = @bottleship_gate_page;"));
        assert!(text.contains(
            "location @bottleship_gate_page {\n        rewrite ^ /.bottleship/gate break;\n        proxy_pass http://bottleship:8585;\n"
        ));
        // Bottleship and its websites take any upload size (Caddy has no cap, so
        // Bottleship's own limits decide); an app's block keeps nginx's default.
        assert_eq!(text.matches("client_max_body_size 0;").count(), 2);
        assert!(!text.contains("110m"));
        let app_block = text
            .split("# An app behind Bottleship's sign-in")
            .nth(1)
            .unwrap_or("");
        assert!(!app_block.contains("client_max_body_size"));
        assert_eq!(text.matches('{').count(), text.matches('}').count());
        // Every line outside a server block is a comment or the map.
        let mut depth = 0i32;
        for line in text.lines() {
            let trimmed = line.trim();
            if depth == 0 && !trimmed.is_empty() && !trimmed.starts_with('#') {
                assert!(
                    trimmed.starts_with("map ") || trimmed.starts_with("server {"),
                    "{line}"
                );
            }
            depth += line.matches('{').count() as i32 - line.matches('}').count() as i32;
        }
    }

    #[test]
    fn traefik_settings_hide_the_key_from_apps_and_warn_about_the_cookie() {
        let apps = jellyfin();
        let text = traefik(&facts(&apps, &[]));
        assert!(text.contains("middlewares: [bottleship-key, bottleship-gate, bottleship-unkey]"));
        assert!(text.contains("X-Bottleship-Proxy: \"traefik\""));
        assert!(text.contains("can't remove an app's Bottleship pass cookie"));
        assert!(text.contains(
            "bottleship-app-1-pass:\n      rule: \"Host(`tv.example.com`) && Path(`/.bottleship/pass`)\"\n      service: bottleship\n      middlewares: [bottleship-key]\n"
        ));
        assert!(text.contains("url: \"http://jellyfin:8096\""));
        // A visitor's own X-Bottleship-User is cleared before Bottleship is asked.
        assert!(text.contains("X-Bottleship-User: \"\""));
    }
}
