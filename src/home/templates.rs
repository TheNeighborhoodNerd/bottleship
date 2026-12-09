//! Home templates (#461, approved by 2026-12-03): pages that start with
//! ready-made HTML the admin can edit or replace, sandboxed like every page
//! (#464), with Bottleship's own sign-in box placed over them.
//!
//! - **Sign in**: a slow slideshow of backdrops (`/home-backdrops/1` to
//!   `/home-backdrops/6`, artwork from the Jellyfin and Plex libraries the
//!   admin ticked, see [`super::backdrops`]) behind Bottleship's sign-in box.
//! - **Welcome**: the site's name, a description the admin writes, the
//!   welcome message, a Sign in button and what is open to everyone, as it
//!   is when the page is made.
//!
//! Both use `/theme.css` and the system's fonts, load nothing from other
//! sites, and stop moving for people who ask for less motion.

/// The marker a page's HTML holds where Bottleship's sign-in box goes. Its
/// `place` says where: `center` (the default), `start` or `end`.
pub const SIGN_IN_MARKER: &str = "<bottleship-sign-in";

/// Where the sign-in box goes over a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoxPlace {
    Center,
    Start,
    End,
}

impl BoxPlace {
    pub fn class(self) -> &'static str {
        match self {
            Self::Center => "place-center",
            Self::Start => "place-start",
            Self::End => "place-end",
        }
    }
}

/// Whether `html` asks for the sign-in box, and where. Only the marker
/// outside comments counts; anything odd in `place` is the centre.
pub fn sign_in_box(html: &str) -> Option<BoxPlace> {
    let lower = html.to_ascii_lowercase();
    let mut rest = lower.as_str();
    loop {
        let marker = rest.find(SIGN_IN_MARKER)?;
        if let Some(comment) = rest.find("<!--")
            && comment < marker
        {
            let end = rest[comment..].find("-->")?;
            rest = &rest[comment + end + 3..];
            continue;
        }
        let tag_end = rest[marker..]
            .find('>')
            .map_or(rest.len(), |end| marker + end);
        let tag = &rest[marker..tag_end];
        // Exactly the element, not a longer name.
        let after = tag[SIGN_IN_MARKER.len()..].chars().next();
        if !matches!(after, None | Some(' ' | '\t' | '\n' | '\r' | '/')) {
            rest = &rest[marker + SIGN_IN_MARKER.len()..];
            continue;
        }
        let place = if tag.contains("place=\"start\"") || tag.contains("place=start") {
            BoxPlace::Start
        } else if tag.contains("place=\"end\"") || tag.contains("place=end") {
            BoxPlace::End
        } else {
            BoxPlace::Center
        };
        return Some(place);
    }
}

/// `text` safe inside HTML text and quoted attributes.
pub fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

/// How many backdrops the Sign in template shows in turn.
pub const SLIDES: usize = 6;

/// Seconds each backdrop is shown.
const SLIDE_SECONDS: usize = 8;

/// The Sign in template's HTML. `site` is the site's name, `lang` its
/// language code.
pub fn sign_in(site: &str, lang: &str) -> String {
    let total = SLIDES * SLIDE_SECONDS;
    let mut slides = String::new();
    let mut rules = String::new();
    for number in 1..=SLIDES {
        slides.push_str("    <div></div>\n");
        rules.push_str(&format!(
            "  .backdrops div:nth-child({number}) {{ background-image: url(/home-backdrops/{number}); animation-delay: {}s; }}\n",
            (number - 1) * SLIDE_SECONDS
        ));
    }
    // Shown for one slide's share of the loop, with a short fade each side.
    let share = 100.0 / SLIDES as f64;
    format!(
        r#"<!doctype html>
<html lang="{lang}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{site}</title>
<!-- Your site's colours and fonts, from Bottleship. -->
<link rel="stylesheet" href="/theme.css">
<style>
  html, body {{ height: 100%; margin: 0; }}
  body {{
    background: var(--background, #111114);
    color: var(--text, #f5f5f7);
    font-family: var(--font-body, system-ui, sans-serif);
    overflow: hidden;
  }}
  /* The backdrops: artwork from the libraries ticked on Settings > Homepage,
     served by Bottleship. With none, the background colour shows. */
  .backdrops, .shade {{ position: fixed; inset: 0; }}
  .backdrops div {{
    position: absolute;
    inset: 0;
    background-size: cover;
    background-position: center;
    opacity: 0;
    animation: turn {total}s infinite;
  }}
{rules}  @keyframes turn {{
    0% {{ opacity: 0; }}
    3% {{ opacity: 1; }}
    {share_end:.2}% {{ opacity: 1; }}
    {fade_end:.2}% {{ opacity: 0; }}
    100% {{ opacity: 0; }}
  }}
  /* Darker towards the edges, so the sign-in box always reads well. */
  .shade {{ background: radial-gradient(ellipse at center, rgb(0 0 0 / 0.25), rgb(0 0 0 / 0.7)); }}
  /* Less motion asked for: one still picture. */
  @media (prefers-reduced-motion: reduce) {{
    .backdrops div {{ animation: none; }}
    .backdrops div:first-child {{ opacity: 1; }}
  }}
</style>
</head>
<body>
  <div class="backdrops" aria-hidden="true">
{slides}  </div>
  <div class="shade" aria-hidden="true"></div>
  <!-- Bottleship puts its own sign-in box here, over this page, for
       visitors. place can be "center", "start" or "end". -->
  <bottleship-sign-in place="center"></bottleship-sign-in>
</body>
</html>
"#,
        lang = escaped(lang),
        site = escaped(site),
        share_end = share,
        fade_end = share + 3.0,
    )
}

/// One thing open to everyone, for the Welcome template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Open {
    pub name: String,
    pub address: String,
}

/// What the Welcome template is made from.
pub struct Welcome<'a> {
    pub site: &'a str,
    pub lang: &'a str,
    /// What the admin wrote about the site; empty for the placeholder.
    pub description: &'a str,
    /// The welcome message (plain text, blank lines between paragraphs).
    pub message: &'a str,
    pub open: &'a [Open],
    /// "Ask for access": an address to ask at, when the site has one.
    pub ask: Option<&'a str>,
    /// The words, in the admin's language.
    pub words: WelcomeWords<'a>,
}

/// The Welcome template's own words.
pub struct WelcomeWords<'a> {
    pub sign_in: &'a str,
    pub open_heading: &'a str,
    pub ask: &'a str,
    pub write_here: &'a str,
}

/// Plain text as paragraphs, a blank line between them.
fn paragraphs(text: &str) -> String {
    text.split("\n\n")
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(|part| {
            let lines: Vec<String> = part.lines().map(escaped).collect();
            format!("      <p>{}</p>\n", lines.join("<br>"))
        })
        .collect()
}

/// The Welcome template's HTML.
pub fn welcome(page: &Welcome<'_>) -> String {
    // With nothing written, the section holds only a note for the admin
    // (seen in the editor, never by visitors: the empty section is hidden).
    let about = match page.description.trim() {
        "" => format!(
            "    <section class=\"about\"><!-- {} --></section>\n",
            page.words.write_here.replace("--", "-")
        ),
        text => format!(
            "    <section class=\"about\">\n{}    </section>\n",
            paragraphs(text)
        ),
    };
    let message = paragraphs(page.message);
    let mut open = String::new();
    if !page.open.is_empty() {
        open.push_str(&format!(
            "    <section class=\"open\" aria-labelledby=\"open-heading\">\n      <h2 id=\"open-heading\">{}</h2>\n      <ul>\n",
            escaped(page.words.open_heading)
        ));
        for item in page.open {
            open.push_str(&format!(
                "        <li><a href=\"{}\" target=\"_top\">{}</a></li>\n",
                escaped(&item.address),
                escaped(&item.name)
            ));
        }
        open.push_str("      </ul>\n    </section>\n");
    }
    let ask = page
        .ask
        .map(|address| {
            format!(
                "      <a class=\"ask\" href=\"{}\" target=\"_top\">{}</a>\n",
                escaped(address),
                escaped(page.words.ask)
            )
        })
        .unwrap_or_default();
    format!(
        r#"<!doctype html>
<html lang="{lang}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{site}</title>
<!-- Your site's colours and fonts, from Bottleship. -->
<link rel="stylesheet" href="/theme.css">
<style>
  body {{
    margin: 0;
    background: var(--background, #f7f7f8);
    color: var(--text, #1d1d1f);
    font-family: var(--font-body, system-ui, sans-serif);
    line-height: 1.5;
  }}
  main {{ max-width: 44rem; margin: 0 auto; padding: 3rem 1.25rem 4rem; }}
  h1 {{ font-family: var(--font-display, inherit); font-size: clamp(2rem, 6vw, 3rem); margin: 0 0 1rem; }}
  h2 {{ font-family: var(--font-display, inherit); font-size: 1.25rem; margin: 2.5rem 0 0.75rem; }}
  .about {{ font-size: 1.125rem; }}
  .about:empty {{ display: none; }}
  .actions {{ display: flex; flex-wrap: wrap; gap: 0.75rem; margin: 2rem 0; }}
  .actions a {{
    display: inline-block;
    padding: 0.75rem 1.5rem;
    border-radius: var(--corner-radius, 0.5rem);
    font-weight: 600;
    text-decoration: none;
  }}
  .sign-in {{ background: var(--button, #1d1d1f); color: var(--button-text, #fff); }}
  .ask {{ border: 2px solid var(--border, #c7c7cc); color: var(--link, #0b57d0); }}
  a {{ color: var(--link, #0b57d0); }}
  a:focus-visible {{ outline: 3px solid var(--focus-outline, var(--focus, #0b57d0)); outline-offset: 2px; }}
  .open ul {{ list-style: none; padding: 0; display: grid; grid-template-columns: repeat(auto-fill, minmax(12rem, 1fr)); gap: 0.75rem; }}
  .open li a {{
    display: block;
    padding: 1rem;
    background: var(--surface, #fff);
    border: 1px solid var(--border, #c7c7cc);
    border-radius: var(--corner-radius, 0.5rem);
    text-decoration: none;
  }}
  @media (prefers-reduced-motion: no-preference) {{
    .open li a {{ transition: border-color 0.15s; }}
  }}
  .open li a:hover {{ border-color: var(--link, #0b57d0); }}
</style>
</head>
<body>
  <main>
    <h1>{site}</h1>
{about}{message_block}    <div class="actions">
      <a class="sign-in" href="/login" target="_top">{sign_in}</a>
{ask}    </div>
{open}  </main>
</body>
</html>
"#,
        lang = escaped(page.lang),
        site = escaped(page.site),
        message_block = if message.is_empty() {
            String::new()
        } else {
            format!("    <section class=\"message\">\n{message}    </section>\n")
        },
        sign_in = escaped(page.words.sign_in),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_marker_is_found_with_its_place_and_only_outside_comments() {
        assert_eq!(sign_in_box("<p>x</p>"), None);
        assert_eq!(
            sign_in_box("<body><bottleship-sign-in></bottleship-sign-in>"),
            Some(BoxPlace::Center)
        );
        assert_eq!(
            sign_in_box("<BOTTLESHIP-SIGN-IN place=\"end\"/>"),
            Some(BoxPlace::End)
        );
        assert_eq!(
            sign_in_box("<bottleship-sign-in place=start>"),
            Some(BoxPlace::Start)
        );
        assert_eq!(sign_in_box("<!-- <bottleship-sign-in> --><p>x</p>"), None);
        assert_eq!(sign_in_box("<bottleship-sign-inside>"), None);
        assert!(sign_in(&"x".repeat(3), "en").contains("<bottleship-sign-in"));
        assert_eq!(sign_in_box(&sign_in("Lab", "en")), Some(BoxPlace::Center));
    }

    #[test]
    fn the_sign_in_template_loads_only_bottleship_and_holds_still_when_asked() {
        let html = sign_in("Lab <&>", "en");
        assert!(html.contains("<title>Lab &lt;&amp;&gt;</title>"));
        for number in 1..=SLIDES {
            assert!(html.contains(&format!("url(/home-backdrops/{number})")));
        }
        assert!(html.contains("prefers-reduced-motion: reduce"));
        assert!(!html.contains("http"), "{html}");
    }

    fn words() -> WelcomeWords<'static> {
        WelcomeWords {
            sign_in: "Sign in",
            open_heading: "Open to everyone",
            ask: "Ask for access",
            write_here: "Write about your site here.",
        }
    }

    #[test]
    fn the_welcome_template_escapes_everything_and_marks_where_to_write() {
        let open = [Open {
            name: "Photos \"best\"".to_string(),
            address: "/p/photos".to_string(),
        }];
        let html = welcome(&Welcome {
            site: "Sam's <Lab>",
            lang: "en",
            description: "",
            message: "Hello\nthere\n\n<b>Bye</b>",
            open: &open,
            ask: Some("/p/contact"),
            words: words(),
        });
        assert!(html.contains("<h1>Sam&#39;s &lt;Lab&gt;</h1>"));
        assert!(
            html.contains(
                "<section class=\"about\"><!-- Write about your site here. --></section>"
            )
        );
        assert!(html.contains("<p>Hello<br>there</p>"));
        assert!(html.contains("<p>&lt;b&gt;Bye&lt;/b&gt;</p>"));
        assert!(html.contains("<a href=\"/p/photos\" target=\"_top\">Photos &quot;best&quot;</a>"));
        assert!(html.contains("href=\"/login\" target=\"_top\""));
        assert!(html.contains("href=\"/p/contact\""));
        assert!(!html.contains("http"), "{html}");

        let written = welcome(&Welcome {
            site: "Lab",
            lang: "en",
            description: "Films for the family.",
            message: "",
            open: &[],
            ask: None,
            words: words(),
        });
        assert!(written.contains("<p>Films for the family.</p>"));
        assert!(!written.contains("<!-- Write about"));
        assert!(!written.contains("class=\"message\""));
        assert!(!written.contains("class=\"open\""));
        assert!(!written.contains("class=\"ask\""));
    }
}
