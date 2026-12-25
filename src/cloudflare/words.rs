//! The words of "Go online with Cloudflare" (#632), and the text that starts
//! `cloudflared` at home.

use super::{Lacks, Mode};

pub const TITLE: &str = "Go online with Cloudflare";
pub const LEAD: &str = "Six steps on one page. Each one is ticked when Bottleship sees that it worked, and you can stop and come back.";
pub const OPEN: &str = "Go online with Cloudflare, step by step";
pub const OPEN_HINT: &str = "One page with every step in order: the address, the token, the tunnel, Caddy and going online.";
pub const PROXY_LINK: &str = "Behind Cloudflare? Follow the steps on one page.";

pub const DONE: &str = "Done";
pub const NOW: &str = "Now";
pub const LATER: &str = "Later";
pub const CHANGE: &str = "Change";
/// The link's name for a screen reader: there are six.
pub fn change(step: &str) -> String {
    format!("{CHANGE}: {step}")
}
pub fn names(names: &[String]) -> String {
    names.join(", ")
}
/// What happened, and Caddy's reason.
pub fn and_why(said: &str, why: &str) -> String {
    format!("{said} {why}")
}
pub const LOOK_NOW: &str = "Look now";

pub const STEPS: [&str; 6] = [
    "1. Your web address",
    "2. How visitors reach you",
    "3. Let Bottleship into Cloudflare",
    "4. Start the tunnel at home",
    "5. Tell visitors apart",
    "6. Go online",
];

// ----- 1 -----
pub const ADDRESS: &str = "Web address";
pub const ADDRESS_HINT: &str =
    "A name in a domain you have at Cloudflare, such as example.com or home.example.com.";
pub const ADDRESS_SAVE: &str = "Save address";
pub const ADDRESS_HOME: &str =
    "The address saved now only works on your home network. Give one the internet knows.";
pub const ADDRESS_HOME_TYPED: &str =
    "That name only works on a home network. Give one in a domain you have at Cloudflare.";
pub const ADDRESS_BAD: &str =
    "That isn't a web address. Give only the name, like home.example.com.";
pub const ADDRESS_ONLINE: &str =
    "Bottleship is online at the address it has. Take it back to your home network first (step 6).";
pub const ADDRESS_USED: &str = "One of your subdomains or sites already has this address. Change it on the Proxy page, which can take it over.";

// ----- 2 -----
pub const WAY_DONE: &str = "Tunnel: no open ports at home";
pub const WAY: &str = "With a tunnel, a small program at home called cloudflared keeps a line open to Cloudflare, and visitors come in through it. No ports to open on your router.";
pub const WAY_SEES: &str =
    "Cloudflare then sees everything that passes, passwords too, and its free plan limits video.";
pub const WAY_DOES: &str = "Bottleship also updates its part of Caddy, so the two fit together.";
pub const WAY_USE: &str = "Use a tunnel";
pub const WAY_DIRECT: &str =
    "Rather open ports 80 and 443 yourself? Choose Direct on the Cloudflare page.";
pub const WAY_IS_DIRECT: &str =
    "It is set to Direct now: visitors come straight to your home. A tunnel replaces that.";
/// Changing Caddy's certificates or the tunnel's target while online could
/// leave everyone, the owner too, in front of a closed door.
pub const WAY_ONLINE: &str = "Bottleship is online, so this can't be changed now: until the tunnel is connected, nobody could open it, you neither. Take it back to your home network first, change it there, then go online again.";
/// Asked to go online on the Proxy page, after step 2.
pub const USE_STEPS: &str = "Caddy makes its own certificates for the tunnel now, so Bottleship only goes online here, once the tunnel is connected.";
pub const CADDY_FOLD: &str = "Caddy's address, as cloudflared sees it";
pub const CADDY_LABEL: &str = "Caddy's address";
pub const CADDY_HINT: &str = "If Caddy runs in a container, its name: https://caddy:443. If it runs on the computer itself: https://127.0.0.1:443.";
pub const CADDY_FIRST: &str = "Caddy didn't take it, so nothing was changed. Connect Caddy on the Proxy page, then come back.";
pub const CADDY_PAGE: &str = "Open the Proxy page";

// ----- 3 -----
pub const FORM_INTRO: &str =
    "Cloudflare's form opens with the first permission filled in. Do these three things there:";
/// The three things to do there: each piece, and whether it is something to
/// press or pick.
pub fn form_steps(domain: &str) -> [Vec<(&str, bool)>; 3] {
    [
        vec![
            ("Press ", false),
            ("Add more", true),
            (", and pick ", false),
            ("Account", true),
            (", ", false),
            ("Cloudflare Tunnel", true),
            (", ", false),
            ("Edit", true),
            (".", false),
        ],
        vec![
            ("Under Zone Resources, pick ", false),
            (domain, true),
            (". Under Account Resources, pick your account.", false),
        ],
        vec![
            ("Press ", false),
            ("Continue to summary", true),
            (", then ", false),
            ("Create Token", true),
            (", and copy it.", false),
        ],
    ]
}
pub const FORM_OPEN: &str = "Open Cloudflare's form";
/// Cloudflare fills in the form of its page from this. Only DNS can be named
/// in it: what a tunnel needs is added by hand, as the page says.
pub const FORM_ADDRESS: &str = "https://dash.cloudflare.com/profile/api-tokens?permissionGroupKeys=%5B%7B%22key%22%3A%22dns%22%2C%22type%22%3A%22edit%22%7D%5D&accountId=%2A&zoneId=all&name=Bottleship";
pub const TOKEN: &str = "Paste the token here";
pub const TOKEN_HINT: &str = "It is locked away and never shown again.";
pub const TOKEN_SAVE: &str = "Save and check";
pub const TOKEN_EMPTY: &str = "Paste the token first.";
pub const TOKEN_BAD: &str = "That doesn't look like a Cloudflare token.";
pub const TOKEN_AGAIN: &str = "Try again with the saved token";
pub const MAKING: &str =
    "The token is saved. Bottleship is making the tunnel and the address's record.";
pub const MAKING_PILL: &str = "Waiting for Cloudflare";

pub fn token_done(zone: &str) -> String {
    format!("The token works for {zone}")
}

/// Why a token isn't good enough, and what to do about it.
pub fn token_problem(lacks: Lacks, domain: &str, why: &super::CfError) -> String {
    use super::CfError;
    match (lacks, why) {
        (_, CfError::Unreachable(_)) => why.words(),
        (Lacks::Token, _) => "Cloudflare doesn't know this token. Copy it again, or make a new one.".to_string(),
        (Lacks::Zone, _) => format!("The token works, but not for {domain}. In Cloudflare, edit the token and pick its domain under Zone Resources. The domain must be active there."),
        (Lacks::Dns, _) => "The token may not change this domain's records. In Cloudflare, give it the permission Zone, DNS, Edit.".to_string(),
        (Lacks::Tunnel, _) => "The token may not make a tunnel. In Cloudflare, give it the permission Account, Cloudflare Tunnel, Edit, and pick your account under Account Resources.".to_string(),
    }
}

pub fn taken(domain: &str) -> String {
    format!(
        "Cloudflare already has a record for {domain} that Bottleship didn't make, so it was left alone. Remove it in Cloudflare (DNS, Records), then try again."
    )
}

// ----- 4 -----
pub const TUNNEL: &str = "Bottleship made the tunnel. Run this on the computer Caddy runs on. The command holds a secret, so it is only shown after you confirm that it's you.";
pub const TUNNEL_SHOW: &str = "Show the finished file and commands";
pub const TUNNEL_CERTIFICATE: &str = "Behind a tunnel, Caddy can't get a certificate from the internet. Bottleship tells Caddy to use its own for this part of the way, and tells the tunnel to accept it. Visitors still see Cloudflare's.";
pub const TUNNEL_LOOKS: &str =
    "Bottleship looks every few seconds. This step ticks itself once the tunnel is connected.";
pub const TUNNEL_PILL: &str = "Waiting for cloudflared";
pub const TUNNEL_DONE: &str = "cloudflared is connected";

pub const RUN_TITLE: &str = "Start the tunnel at home";
pub const RUN_INTRO: &str = "Paste one of these into a terminal on the computer Caddy runs on, whole and as it is. It writes the file, or starts the container, by itself.";
pub const RUN_SECRET: &str = "Keep it to yourself: whoever has it can answer for your address.";
pub const RUN_PODMAN: &str = "Podman";
pub const RUN_PODMAN_HINT: &str =
    "As the user that runs Caddy. It starts again by itself after a restart.";
pub const RUN_DOCKER: &str = "Docker";
pub const RUN_COMPOSE: &str = "As a Compose service, beside Caddy in its own file";
pub const RUN_BACK: &str = "Back to the steps";

// ----- 5 -----
pub const APART: &str = "Every visit now comes in through the tunnel. Until Caddy knows that, everyone shares one address, and one person's wrong passwords lock out everyone.";
pub const APART_SEEN: &str = "The tunnel was seen at";
pub const APART_TRUST: &str = "Trust this address";
pub const APART_ALSO: &str = "This also says that a proxy stands in front of Caddy on purpose, so you don't have to tick that on the Proxy page.";
pub const APART_AGAIN: &str = "If cloudflared gets another address, for instance after a restart, this step loses its tick. Everyone then shares one address until you press this again.";
pub const APART_SHARED: &str = "The tunnel arrives at Caddy with an address that others at home arrive with too, such as a container network's gateway. If Caddy trusted it, anyone at home could pretend to come from anywhere, so it can't be trusted.";
pub const APART_SHARED_DO: &str = "Give cloudflared an address of its own: in step 2, set Caddy's address to the name of Caddy's container, such as https://caddy:443. Then run the new command from step 4, which puts cloudflared in Caddy's network.";
pub const APART_SHARED_LINK: &str = "Change step 2";
pub const APART_ALREADY: &str = "Caddy already tells visitors apart. Bottleship only needs to know that the proxy in front of Caddy is there on purpose.";
pub const APART_EXPECT: &str = "It is there on purpose";
pub const APART_DONE: &str = "Visitors keep their own address";
pub const APART_LOOKING: &str = "Bottleship is opening your address from outside.";
pub const APART_PILL: &str = "Waiting for a visit";
pub const APART_CHANGED: &str = "Caddy couldn't be told, so nothing was changed.";
pub const APART_MOVED: &str = "The tunnel's address has changed since the page was drawn. Look at the new one, then press again.";
pub const APART_NOT_HOME: &str = "The tunnel was seen at an address that isn't on your home network, so it can't be trusted here.";
pub const APART_OFF: &str = "To stop using it, open the Proxy page, More.";

// ----- 6 -----
pub const ONLINE: &str = "Bottleship then answers only through Caddy, over https.";
pub const ONLINE_NEEDS: &str = "Every admin needs two-factor:";
pub const ONLINE_YOU: &str = "you have it";
pub const ONLINE_ALL: &str = "everyone has it";
pub const ONLINE_MISSING: &str = "still to set it up:";
pub const ONLINE_GO: &str = "Go online";
pub const ONLINE_BACK: &str = "Back to my home network only";
pub const ONLINE_BACK_HINT: &str =
    "Bottleship then answers at home again, and nobody outside reaches it.";
pub const BROKEN: &str = "Bottleship is online, but the step marked Now needs a look.";
pub const NOT_YET: &str =
    "Something changed since the page was drawn. The step marked Now comes first.";
pub const BANNER: &str = "You are online.";

pub fn online_then(domain: &str) -> String {
    format!(
        "Bottleship then opens https://{domain} from outside and says whether it worked. One press takes it back to your home network only."
    )
}

pub fn online_done(domain: &str) -> String {
    format!("Online at https://{domain}")
}

pub fn answers(domain: &str) -> String {
    format!("https://{domain} answers from outside.")
}

pub const WENT_WELL: &str =
    "Bottleship is online, and it answered from outside. From now on, open it here:";
pub const WENT_BADLY: &str = "Bottleship is online, but it didn't answer from outside just now.";
pub const WENT_BADLY_DO: &str = "Give it a minute, then open it here. If it stays shut, this command on the server takes Bottleship back to your home network:";

// ----- what a look from outside said -----
pub const NO_NAME: &str =
    "The internet doesn't know the name yet. That can take a few minutes after the record is made.";
pub fn no_answer(why: &str) -> String {
    format!("The address doesn't answer from outside yet ({why}).")
}

/// Cloudflare answered, and the visit never came to Bottleship.
pub fn never_arrived(status: u16, caddy: &str) -> String {
    format!(
        "Cloudflare answers, but the visit doesn't come through Caddy (answer {status}). cloudflared must reach Caddy at {caddy}: both in the same container network, or give Caddy's right address in step 2."
    )
}

pub fn bad_answer(status: u16) -> String {
    format!("The visit came through, but was answered with {status}.")
}

pub const NOT_CLOUDFLARE: &str = "The visit came to Caddy without passing Cloudflare. Look at the address's record in Cloudflare: it should be proxied.";
pub const CADDY_NOT_BACK: &str = "Saved, but Caddy couldn't be told to get public certificates again, so visitors may see a warning. Once Caddy answers, save this again.";

/// The mode, when it isn't the tunnel.
pub fn mode_note(mode: Mode) -> Option<&'static str> {
    (mode == Mode::Direct).then_some(WAY_IS_DIRECT)
}

/// The container, its file and its service: a name of our own, so the paste
/// never replaces a `cloudflared` the owner runs for something else.
const CONTAINER: &str = "bottleship-cloudflared";
const IMAGE: &str = "docker.io/cloudflare/cloudflared:2025.11.1";

/// How `cloudflared` reaches Caddy: on the computer itself, or in the
/// network of Caddy's container, which the commands look up by its name.
fn caddy_container(caddy_address: &str) -> Option<&str> {
    let rest = caddy_address
        .strip_prefix("https://")
        .or_else(|| caddy_address.strip_prefix("http://"))?;
    let host = rest.split(':').next().unwrap_or(rest);
    let itself = host == "localhost" || host.parse::<std::net::IpAddr>().is_ok();
    (!itself).then_some(host)
}

/// The lines that find the network (`NET`), for `podman` or `docker`.
fn network_lines(engine: &str, caddy_address: &str) -> String {
    match caddy_container(caddy_address) {
        None => "NET=host\n".to_string(),
        Some(name) => format!(
            "NET=$({engine} inspect {name} --format '{{{{range $n, $_ := .NetworkSettings.Networks}}}}{{{{println $n}}}}{{{{end}}}}' | head -n 1)\n"
        ),
    }
}

fn not_found(caddy_address: &str) -> String {
    let name = caddy_container(caddy_address).unwrap_or("caddy");
    format!(
        "if [ -z \"$NET\" ]; then echo \"No container called {name} with a network of its own was found. Nothing was changed.\"; else\n"
    )
}

/// One paste for Podman: the finished Quadlet file and its start. The token
/// and the address were checked before (letters, digits and a few signs), so
/// nothing in them means anything to a shell.
pub fn podman_commands(token: &str, caddy_address: &str) -> String {
    format!(
        "{network}{check}mkdir -p ~/.config/containers/systemd\n\
         (umask 077; cat > ~/.config/containers/systemd/{CONTAINER}.container) <<END\n\
         [Unit]\n\
         Description=Cloudflare tunnel for Bottleship\n\
         \n\
         [Container]\n\
         ContainerName={CONTAINER}\n\
         Image={IMAGE}\n\
         Exec=tunnel --no-autoupdate run\n\
         Environment=TUNNEL_TOKEN={token}\n\
         Network=$NET\n\
         \n\
         [Service]\n\
         Restart=always\n\
         \n\
         [Install]\n\
         WantedBy=default.target\n\
         END\n\
         systemctl --user daemon-reload\n\
         systemctl --user restart {CONTAINER}\n\
         fi\n",
        network = network_lines("podman", caddy_address),
        check = not_found(caddy_address),
    )
}

/// The same for Docker: one container.
pub fn docker_commands(token: &str, caddy_address: &str) -> String {
    format!(
        "{network}{check}docker rm -f {CONTAINER} 2>/dev/null\n\
         docker run -d --name {CONTAINER} --restart unless-stopped --network \"$NET\" \\\n  \
         -e TUNNEL_TOKEN={token} \\\n  \
         {IMAGE} tunnel --no-autoupdate run\n\
         fi\n",
        network = network_lines("docker", caddy_address),
        check = not_found(caddy_address),
    )
}
