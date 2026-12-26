//! What Bottleship and Ghostship say to each other, and the secure channel
//! they say it over (step 44a). Shared, so both sides agree.
//!
//! The channel is the Noise protocol (as in WireGuard), carried in WebSocket
//! binary messages:
//! - **Pairing:** `Noise_NNpsk0`, its pre-shared key made from the secret part
//!   of the pairing code, which is never sent. Inside, each side sends its
//!   long-term public key.
//! - **Afterwards:** `Noise_KK`: both already know each other's key, so the
//!   handshake proves who each is; everything after is encrypted, and Noise's
//!   counters refuse anything replayed, reordered or changed.

pub mod alerts;
pub mod app_files;
pub mod apps;
pub mod conditions;
pub mod create;
pub mod custom_templates;
pub mod drives;
pub mod engine_info;
pub mod events;
pub mod host_changes;
pub mod host_live;
pub mod host_sheets;
pub mod hostwatch;
pub mod images;
pub mod import_files;
pub mod inspect;
pub mod inventory;
pub mod kinds;
pub mod labels;
pub mod lldp;
pub mod logs;
pub mod net;
pub mod own_file;
pub mod passkey;
pub mod podman;
pub mod processes;
pub mod progress;
pub mod protected;
pub mod raw_inspect;
pub mod registries;
pub mod reveal;
pub mod scan;
pub mod self_update;
pub mod services;
pub mod snmp;
pub mod stacks;
pub mod storage;
pub mod storage_create;
pub mod system;
pub mod terminal;
pub mod totp;
pub mod trouble;
pub mod units;
pub mod updates;
pub mod vms;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Pairing: Ghostship starts, knowing only the code.
pub const PAIR_PATTERN: &str = "Noise_NNpsk0_25519_ChaChaPoly_BLAKE2s";
/// Every connection after pairing: Ghostship starts, both keys known.
pub const SESSION_PATTERN: &str = "Noise_KK_25519_ChaChaPoly_BLAKE2s";
/// Mixed into every handshake, so a message from another protocol (or
/// another version of this one) can never be mistaken for ours.
pub const PROLOGUE: &[u8] = b"ghostship v1";
/// The largest message either side sends (Noise allows 65535).
pub const MAX_MESSAGE: usize = 60 * 1024;
/// How far a request's time may be from Ghostship's clock.
pub const MAX_CLOCK_SKEW_SECONDS: i64 = 120;
/// A long-term X25519 key's length.
pub const KEY_LEN: usize = 32;

/// What a host may let Ghostship do (`GHOSTSHIP_ALLOW`), shared so
/// Bottleship can tell which words a machine gives (its menus follow them).
/// New words are only ever appended: Bottleship keeps a word's place as a bit,
/// and there is room for 64 (32 until 2026-12-13). Only the words travel and
/// are stored, never the bits, so the width can grow without either side
/// changing what it sends.
pub const ALLOW_WORDS: &[&str] = &[
    "stats",
    "temperatures",
    "disks",
    "containers",
    "start",
    "stop",
    "restart",
    "logs",
    "update",
    "watch",
    "devices",
    "sweep",
    "suricata",
    "hostwatch",
    "services",
    "wake",
    "gpus",
    "units",
    "unit_control",
    "drives",
    // C1 and C5 (2026-12-13): container details; removing unused images and
    // networks; removing unused volumes (host only); pods; removing a pod.
    "inspect",
    "prune",
    "prune_volumes",
    "pods",
    "remove",
    // C2 (2026-12-13): registry logins kept on the machine.
    "registries",
    // Reading the machine's own lldpd (Scanopy port, P5).
    "lldp",
    // Asking app ports one question each in the service check (Scanopy port, P3b).
    "identify",
    // Reading switches over SNMP, with read-only credentials kept on the
    // machine (Scanopy port, S2). Host only.
    "snmp",
    // C3 (2026-12-13): the full text of stack files; writing and deploying
    // stacks in Ghostship's own folders. Both host only.
    "stack_read",
    "stack_write",
    // Security review (2026-12-13): stacks may have powers over the host
    // (privileged, devices, the host's network, any folder). Host only.
    "stack_powers",
    // C5 Task 2 (2026-12-14): kill a container, pause and resume it, run
    // its health check now, rename it ("remove" is above).
    "kill",
    "pause",
    "healthcheck",
    "rename",
    // C5 Task 3: a running container's restart policy, and joining or
    // leaving networks.
    "reconfigure",
    // C5 Task 6: a container's processes.
    "processes",
    // C5 Tasks 2b and 4: making pods and containers.
    "create",
    // C5 Task 10: making volumes and networks.
    "storage_create",
    // C5 Task 11: the engine's events.
    "events",
    // C5 Task 9: pulling, naming, saving and moving images.
    "images",
    // C5 decision 1 and Task 7: a shell in a container, and showing a
    // hidden value (whoever can open a shell can read it anyway). Machine
    // only.
    "console",
    // Copying one known file out of a known app, to import it (2026-12-17).
    // Machine only: it can hold the app's passwords.
    "app_files",
    // Listing the virtual machines of a libvirt host, read only (S4, 2026-12-17).
    // Machine only.
    "vms",
    // The host itself (0.0.6): its system logs (a journal can hold anything
    // the machine's programs say), disks, network settings and accounts.
    // Machine only.
    "system_logs",
    "disks_read",
    "network_read",
    "accounts_read",
    "disks_change",
    "network_change",
    "accounts_change",
    // Copying the files an import knows by name out of one folder the host
    // gives for it, for a day (2026-12-25). Machine only: they can hold
    // passwords.
    "import_files",
    // The "Update Ghostship" button.
    "update_ghostship",
];

/// Words only the host's own `GHOSTSHIP_ALLOW` can give: with these a
/// Bottleship that is broken into could change the host, or read secrets
/// from it.
pub const HOST_ONLY_WORDS: [&str; 11] = [
    "unit_control",
    "prune_volumes",
    "stack_read",
    "stack_write",
    "stack_powers",
    "console",
    "app_files",
    "disks_change",
    "network_change",
    "accounts_change",
    "import_files",
];

/// Words the host's own Ghostship code turns on and off from Bottleship
/// (#628), where the host has what they need: those that only look, and
/// updating Ghostship itself. A passkey
/// can't: a Bottleship that is broken into could ask for one during a
/// sign-in. The host says which ones it can do
/// ([`FromGhostship::Allowed`], `by_code`).
pub const CODE_ONLY_WORDS: [&str; 13] = [
    "sweep",
    "suricata",
    "hostwatch",
    "services",
    "lldp",
    "identify",
    "snmp",
    "vms",
    "system_logs",
    "disks_read",
    "network_read",
    "accounts_read",
    "update_ghostship",
];

/// Why something on the channel was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChannelError {
    /// The handshake or a message failed its check: the wrong code or key,
    /// or something changed, replayed or out of order.
    NotTrusted,
    /// Too big, or not a message this version understands.
    Malformed,
    /// A key of the wrong length.
    BadKey,
}

impl std::fmt::Display for ChannelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NotTrusted => {
                "the other side couldn't be trusted (wrong code or key, or the message was changed)"
            }
            Self::Malformed => "a message that was too big or not understood",
            Self::BadKey => "a key of the wrong length",
        })
    }
}

impl std::error::Error for ChannelError {}

impl From<snow::Error> for ChannelError {
    fn from(_: snow::Error) -> Self {
        Self::NotTrusted
    }
}

fn params(pattern: &str) -> Result<snow::params::NoiseParams, ChannelError> {
    pattern.parse().map_err(|_| ChannelError::Malformed)
}

/// A long-term key pair (X25519).
#[derive(Clone)]
pub struct Keypair {
    pub private: [u8; KEY_LEN],
    pub public: [u8; KEY_LEN],
}

impl std::fmt::Debug for Keypair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Keypair")
            .field("public", &self.public)
            .finish_non_exhaustive()
    }
}

impl Keypair {
    /// The key pair for a private key Bottleship derives (X25519 clamps any
    /// 32 bytes into a valid key).
    pub fn from_private(private: [u8; KEY_LEN]) -> Self {
        let public = curve25519_dalek::MontgomeryPoint::mul_base_clamped(private).to_bytes();
        Self { private, public }
    }

    /// A new random key pair.
    pub fn generate() -> Result<Self, ChannelError> {
        let made = snow::Builder::new(params(SESSION_PATTERN)?).generate_keypair()?;
        Ok(Self {
            private: private_key(&made.private)?,
            public: key(&made.public)?,
        })
    }
}

/// Random bytes, from the same system source the keys come from (a new key
/// pair's private half, hashed), for secrets that aren't keys.
pub fn random_bytes() -> Result<[u8; 32], ChannelError> {
    let pair = Keypair::generate()?;
    let mut hash = Sha256::new();
    hash.update(b"ghostship random v1\0");
    hash.update(pair.private);
    Ok(hash.finalize().into())
}

/// Bytes as a public key, if they are the right length and a real point of
/// high order (a low-order or off-curve key would let anyone pass the
/// handshake with it, so one is never kept).
pub fn key(bytes: &[u8]) -> Result<[u8; KEY_LEN], ChannelError> {
    let key = private_key(bytes)?;
    // On the curve, in the prime-order group (no small-order part), and
    // written the one usual way (so two spellings of one key can't pass as
    // two keys).
    let usable = curve25519_dalek::MontgomeryPoint(key)
        .to_edwards(0)
        .is_some_and(|edwards| {
            edwards.is_torsion_free() && edwards.to_montgomery().to_bytes() == key
        });
    if usable {
        Ok(key)
    } else {
        Err(ChannelError::BadKey)
    }
}

/// Bytes as a private key (any 32 bytes).
fn private_key(bytes: &[u8]) -> Result<[u8; KEY_LEN], ChannelError> {
    bytes.try_into().map_err(|_| ChannelError::BadKey)
}

/// The session handshake's prologue: names the machine, so a message for
/// one machine can never pass as another's.
fn session_prologue(machine: &str) -> Vec<u8> {
    [PROLOGUE, b" session ", machine.as_bytes()].concat()
}

// ------------------------------------------------------------------ codes

/// Crockford's base32: no I, L, O or U, so it is easy to read out and type.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// Characters in a pairing code: 4 that say which machine, 12 secret.
pub const CODE_CHARS: usize = 16;
const CODE_ID_CHARS: usize = 4;
/// Argon2id's cost for the pre-shared key: 19 MiB and two passes (OWASP's
/// lowest advised setting), a fraction of a second even on a Raspberry Pi.
const PSK_MEMORY_KIB: u32 = 19 * 1024;
const PSK_PASSES: u32 = 2;

/// A pairing code, `XXXX-XXXX-XXXX-XXXX`. The first group says which waiting
/// machine it is for (sent in the clear); the other twelve characters (60
/// bits) are the secret, never sent: both sides make the pre-shared key from
/// them.
#[derive(Clone, PartialEq, Eq)]
pub struct PairingCode {
    chars: [u8; CODE_CHARS],
}

impl std::fmt::Debug for PairingCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PairingCode({}-…)", self.id())
    }
}

impl PairingCode {
    /// A code from 10 random bytes (80 bits, one character each 5).
    pub fn from_random(random: &[u8; 10]) -> Self {
        let mut bits: u128 = 0;
        for byte in random {
            bits = (bits << 8) | u128::from(*byte);
        }
        let mut chars = [b'0'; CODE_CHARS];
        for (place, char) in chars.iter_mut().enumerate() {
            let shift = 5 * (CODE_CHARS - 1 - place);
            let index = usize::try_from((bits >> shift) & 0x1f).unwrap_or(0);
            *char = ALPHABET.get(index).copied().unwrap_or(b'0');
        }
        Self { chars }
    }

    /// Reads a code as typed: dashes and spaces ignored, any case, and the
    /// letters people confuse read as the digits they look like.
    pub fn parse(typed: &str) -> Option<Self> {
        let mut chars = [b'0'; CODE_CHARS];
        let mut count = 0;
        for c in typed.chars() {
            let c = match c.to_ascii_uppercase() {
                '-' | ' ' => continue,
                'O' => '0',
                'I' | 'L' => '1',
                c => c,
            };
            let byte = u8::try_from(c).ok().filter(|b| ALPHABET.contains(b))?;
            *chars.get_mut(count)? = byte;
            count += 1;
        }
        (count == CODE_CHARS).then_some(Self { chars })
    }

    /// The part that says which machine (not secret).
    pub fn id(&self) -> String {
        String::from_utf8_lossy(self.chars.get(..CODE_ID_CHARS).unwrap_or(&[])).into_owned()
    }

    /// The pre-shared key from the secret part, stretched with Argon2id
    /// (salted with the code's id), so a captured first message can't be
    /// used to guess the secret quickly offline (#188).
    pub fn psk(&self) -> Result<[u8; 32], ChannelError> {
        let params = argon2::Params::new(PSK_MEMORY_KIB, PSK_PASSES, 1, Some(32))
            .map_err(|_| ChannelError::BadKey)?;
        let salt = [&b"ghostship pairing code v2:"[..], self.id().as_bytes()].concat();
        let mut key = [0u8; 32];
        argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params)
            .hash_password_into(
                self.chars.get(CODE_ID_CHARS..).unwrap_or(&[]),
                &salt,
                &mut key,
            )
            .map_err(|_| ChannelError::BadKey)?;
        Ok(key)
    }

    /// As shown: four groups of four.
    pub fn shown(&self) -> String {
        self.chars
            .chunks(4)
            .map(|group| String::from_utf8_lossy(group).into_owned())
            .collect::<Vec<_>>()
            .join("-")
    }
}

// --------------------------------------------------------------- handshakes

/// The first pairing message from Ghostship: the code's id in the clear,
/// then the Noise message.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairHello {
    pub code_id: String,
    #[serde(with = "bytes")]
    pub noise: Vec<u8>,
}

/// The first message of every later connection: which machine, in the
/// clear, then the Noise message.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionHello {
    pub machine: String,
    #[serde(with = "bytes")]
    pub noise: Vec<u8>,
}

/// What Ghostship tells Bottleship inside the pairing handshake.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GhostshipIntro {
    #[serde(with = "bytes")]
    pub public_key: Vec<u8>,
    pub hostname: String,
    pub version: String,
}

/// What Bottleship answers inside the pairing handshake.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BottleshipIntro {
    #[serde(with = "bytes")]
    pub public_key: Vec<u8>,
    /// The machine's id, which Ghostship names when it connects.
    pub machine: String,
}

fn buffer() -> Vec<u8> {
    vec![0u8; MAX_MESSAGE + 1024]
}

/// Ghostship's side of pairing, between its two messages.
pub struct PairStarted {
    state: snow::HandshakeState,
}

/// Ghostship starts pairing: the first message to send.
pub fn pair_start(
    code: &PairingCode,
    intro: &GhostshipIntro,
) -> Result<(PairStarted, Vec<u8>), ChannelError> {
    let psk = code.psk()?;
    let mut state = snow::Builder::new(params(PAIR_PATTERN)?)
        .prologue(PROLOGUE)?
        .psk(0, &psk)?
        .build_initiator()?;
    let payload = serde_json::to_vec(intro).map_err(|_| ChannelError::Malformed)?;
    let mut out = buffer();
    let len = state.write_message(&payload, &mut out)?;
    out.truncate(len);
    let hello = PairHello {
        code_id: code.id(),
        noise: out,
    };
    let sent = serde_json::to_vec(&hello).map_err(|_| ChannelError::Malformed)?;
    Ok((PairStarted { state }, sent))
}

impl PairStarted {
    /// Reads Bottleship's answer: its key and the machine's id.
    pub fn finish(mut self, answer: &[u8]) -> Result<BottleshipIntro, ChannelError> {
        let mut payload = buffer();
        let len = self.state.read_message(answer, &mut payload)?;
        if !self.state.is_handshake_finished() {
            return Err(ChannelError::NotTrusted);
        }
        let intro: BottleshipIntro = serde_json::from_slice(payload.get(..len).unwrap_or(&[]))
            .map_err(|_| ChannelError::Malformed)?;
        key(&intro.public_key)?;
        Ok(intro)
    }
}

/// Reads the code's id from Ghostship's first pairing message, so Bottleship
/// can find the code it means.
pub fn pair_hello(first: &[u8]) -> Result<PairHello, ChannelError> {
    if first.len() > MAX_MESSAGE {
        return Err(ChannelError::Malformed);
    }
    serde_json::from_slice(first).map_err(|_| ChannelError::Malformed)
}

/// Bottleship's side of pairing: checks Ghostship's message with the code it
/// issued, and makes the answer. A wrong code fails here.
/// `psk` is the code's [`PairingCode::psk`] (Bottleship keeps only that).
pub fn pair_answer(
    psk: &[u8; 32],
    hello: &PairHello,
    answer: &BottleshipIntro,
) -> Result<(GhostshipIntro, Vec<u8>), ChannelError> {
    let mut state = snow::Builder::new(params(PAIR_PATTERN)?)
        .prologue(PROLOGUE)?
        .psk(0, psk)?
        .build_responder()?;
    let mut payload = buffer();
    let len = state.read_message(&hello.noise, &mut payload)?;
    let intro: GhostshipIntro = serde_json::from_slice(payload.get(..len).unwrap_or(&[]))
        .map_err(|_| ChannelError::Malformed)?;
    key(&intro.public_key)?;
    let reply = serde_json::to_vec(answer).map_err(|_| ChannelError::Malformed)?;
    let mut out = buffer();
    let len = state.write_message(&reply, &mut out)?;
    out.truncate(len);
    Ok((intro, out))
}

/// Ghostship's side of a connection, between its two messages.
pub struct SessionStarted {
    state: snow::HandshakeState,
}

/// Ghostship starts a connection: the first message to send.
pub fn session_start(
    machine: &str,
    own: &Keypair,
    bottleship: &[u8; KEY_LEN],
) -> Result<(SessionStarted, Vec<u8>), ChannelError> {
    let prologue = session_prologue(machine);
    let mut state = snow::Builder::new(params(SESSION_PATTERN)?)
        .prologue(&prologue)?
        .local_private_key(&own.private)?
        .remote_public_key(bottleship)?
        .build_initiator()?;
    let mut out = buffer();
    let len = state.write_message(&[], &mut out)?;
    out.truncate(len);
    let hello = SessionHello {
        machine: machine.to_string(),
        noise: out,
    };
    let sent = serde_json::to_vec(&hello).map_err(|_| ChannelError::Malformed)?;
    Ok((SessionStarted { state }, sent))
}

impl SessionStarted {
    /// Reads Bottleship's answer; the channel is then open.
    pub fn finish(mut self, answer: &[u8]) -> Result<Channel, ChannelError> {
        let mut payload = buffer();
        self.state.read_message(answer, &mut payload)?;
        if !self.state.is_handshake_finished() {
            return Err(ChannelError::NotTrusted);
        }
        Ok(Channel {
            state: self.state.into_transport_mode()?,
        })
    }
}

/// Reads which machine is connecting, so Bottleship can find its key.
pub fn session_hello(first: &[u8]) -> Result<SessionHello, ChannelError> {
    if first.len() > MAX_MESSAGE {
        return Err(ChannelError::Malformed);
    }
    serde_json::from_slice(first).map_err(|_| ChannelError::Malformed)
}

/// Bottleship's side of a connection: proves the machine holds the key it
/// paired with, and answers. The channel is then open.
pub fn session_answer(
    hello: &SessionHello,
    own: &Keypair,
    ghostship: &[u8; KEY_LEN],
) -> Result<(Channel, Vec<u8>), ChannelError> {
    let prologue = session_prologue(&hello.machine);
    let mut state = snow::Builder::new(params(SESSION_PATTERN)?)
        .prologue(&prologue)?
        .local_private_key(&own.private)?
        .remote_public_key(ghostship)?
        .build_responder()?;
    let mut payload = buffer();
    state.read_message(&hello.noise, &mut payload)?;
    let mut out = buffer();
    let len = state.write_message(&[], &mut out)?;
    out.truncate(len);
    if !state.is_handshake_finished() {
        return Err(ChannelError::NotTrusted);
    }
    Ok((
        Channel {
            state: state.into_transport_mode()?,
        },
        out,
    ))
}

/// An open channel: messages in and out, encrypted and checked.
pub struct Channel {
    state: snow::TransportState,
}

impl std::fmt::Debug for Channel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Channel").finish_non_exhaustive()
    }
}

impl Channel {
    /// One message, sealed.
    pub fn seal<T: Serialize>(&mut self, message: &T) -> Result<Vec<u8>, ChannelError> {
        let plain = serde_json::to_vec(message).map_err(|_| ChannelError::Malformed)?;
        if plain.len() > MAX_MESSAGE {
            return Err(ChannelError::Malformed);
        }
        let mut out = buffer();
        let len = self.state.write_message(&plain, &mut out)?;
        out.truncate(len);
        Ok(out)
    }

    /// One message, opened and checked. After a failure the channel must be
    /// closed (Noise's counters no longer match).
    pub fn open<T: for<'de> Deserialize<'de>>(&mut self, sealed: &[u8]) -> Result<T, ChannelError> {
        if sealed.len() > MAX_MESSAGE + 1024 {
            return Err(ChannelError::Malformed);
        }
        let mut plain = buffer();
        let len = self.state.read_message(sealed, &mut plain)?;
        serde_json::from_slice(plain.get(..len).unwrap_or(&[])).map_err(|_| ChannelError::Malformed)
    }
}

// ----------------------------------------------------------------- messages

/// From Ghostship to Bottleship.
// A reading is by far the largest message and is sent every few seconds;
// boxing it would only add an allocation to the common case.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FromGhostship {
    /// Sent first on every connection.
    Hello {
        version: String,
        hostname: String,
        os: String,
        arch: String,
        /// What its host allows (`GHOSTSHIP_ALLOW`).
        allowed: Vec<String>,
        /// The requests it understands beyond the first version's (step 51):
        /// [`inventory::FEATURE_INVENTORY`], [`inventory::FEATURE_HOSTWATCH`],
        /// [`FEATURE_SECURITY`], [`services::FEATURE_SERVICES`],
        /// [`services::FEATURE_WAKE`], [`FEATURE_NAMES`], [`units::FEATURE_UNITS`].
        /// Missing from an older Ghostship, which gets none of them.
        #[serde(default)]
        features: Vec<String>,
        /// Which machine and account it runs as (C3), so Bottleship can
        /// group several rootless Ghostships on one machine. Missing from an
        /// older Ghostship.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seat: Option<stacks::Seat>,
        /// What kind of machine this is (its distribution, processor and
        /// threads), for the host page's header. Missing from an older
        /// Ghostship.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        details: Option<HostDetails>,
    },
    Stats(Stats),
    Containers {
        at: i64,
        containers: Vec<Container>,
        /// Why the list couldn't be read this time (#520). Then `containers`
        /// is the last list that was read, not a new one: Bottleship keeps
        /// its own and shows the reason. Missing from an older Ghostship.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        problem: Option<String>,
    },
    /// It forgot its keys, as Bottleship asked.
    Forgotten,
    /// The answer to a request with an id (an action, an unlock, a new
    /// allow list): done, or refused and why.
    Result {
        id: u64,
        ok: bool,
        message: String,
    },
    /// What it allows now, and until when changes are unlocked (step 44b).
    /// Sent after its Hello and after every change.
    Allowed {
        allowed: Vec<String>,
        unlocked_until: Option<i64>,
        /// The passkeys that may approve a change (their public `pk1:`
        /// lines, #610), and the number the next approval must name.
        #[serde(default)]
        passkeys: Vec<String>,
        #[serde(default)]
        passkey_once: Option<String>,
        /// Whether `ghostship qr` has shown this host's own code (#622):
        /// before that, nobody has one to give. Missing from an older one.
        #[serde(default)]
        code_ready: Option<bool>,
        /// Which of [`CODE_ONLY_WORDS`] the host's own code can turn on and
        /// off here (#628). Missing from an older Ghostship, where only the
        /// host's file does.
        #[serde(default)]
        by_code: Option<Vec<String>>,
    },
    /// Log alert rules matched (C6): at most [`alerts::MAX_MATCHES_PER_MESSAGE`], after
    /// [`ToGhostship::WatchRules`].
    LogMatches {
        matches: Vec<alerts::LogMatch>,
    },
    /// Event alert rules matched (C6).
    EventMatches {
        matches: Vec<alerts::EventMatch>,
    },
    /// Usage alert rules matched (C6).
    MetricMatches {
        matches: Vec<alerts::MetricMatch>,
    },
    /// A container's log lines, answering [`ToGhostship::Logs`] (step 44c).
    LogLines {
        id: u64,
        lines: Vec<LogLine>,
    },
    /// An update finished (step 44d): it is answered at once ("updating"),
    /// and this follows minutes later.
    Updated {
        container: String,
        outcome: UpdateOutcome,
        message: String,
        /// "Recreate" without a download that didn't bring the container up to
        /// date (the same image, or one older than the newest): what was said
        /// of a newer image stands. Older ends leave it out. Sent as
        /// `same_image`, which nightly builds already use.
        #[serde(
            default,
            rename = "same_image",
            skip_serializing_if = "updates::is_false"
        )]
        keeps_mark: bool,
        /// The id of the request this ends, so it can't end another one.
        /// Older ends leave it out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request: Option<u64>,
    },
    /// What an update is doing now (#686), after
    /// [`ToGhostship::ProgressAsk`].
    UpdateProgress(progress::UpdateProgress),
    /// Whether the button works here ([`self_update`]).
    SelfUpdateStatus(self_update::Status),
    /// The answer to [`ToGhostship::SelfUpdate`]: started, or why not.
    SelfUpdateAnswer {
        id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refused: Option<self_update::Blocked>,
    },
    /// What the last run did.
    SelfUpdateDone(self_update::Outcome),
    /// What happened while Ghostship couldn't reach Bottleship (step 44e):
    /// sent once, after Hello, on the first connection back.
    Away(AwaySummary),
    /// The devices in this machine's neighbour table (step 44, network
    /// map), with `devices` allowed: at most [`MAX_NEIGHBOURS`].
    Devices {
        at: i64,
        devices: Vec<Neighbour>,
    },
    /// Suricata's alerts and health (step 50, `f143`), only with
    /// `suricata` allowed by the host itself: at most one every
    /// [`SECURITY_REPORT_SECONDS`].
    Security(SecurityReport),
    /// One page of the answer to [`ToGhostship::Inventory`] (step 51).
    Inventory(inventory::InventoryPage),
    /// The answer to [`ToGhostship::HostWatch`] (step 51c).
    HostWatch(hostwatch::HostWatchReport),
    /// The answer to [`ToGhostship::ServicesAsk`] (step 52, f152).
    Services(services::ServicesReport),
    /// The answer to [`ToGhostship::LldpAsk`] (Scanopy port, P5): at most
    /// [`lldp::MAX_NEIGHBOURS`].
    Lldp(lldp::LldpReport),
    /// The answer to [`ToGhostship::VmsAsk`] (Scanopy port, S4): at most
    /// [`vms::MAX_VMS`], each checked.
    Vms(vms::VmsReport),
    /// The answer to [`ToGhostship::ScanAsk`] (Scanopy port, P3 Scan): the
    /// sweep going on now and the last [`scan::MAX_RUNS`] runs.
    Scan(scan::ScanReport),
    /// The answer to [`ToGhostship::SnmpAsk`] (Scanopy port, S2): at most
    /// [`snmp::MAX_SWITCHES`], each checked.
    Snmp(snmp::SnmpReport),
    /// The answer to [`ToGhostship::SnmpCountersAsk`]: the bytes each
    /// switch counted on its ports, each switch checked.
    SnmpCounters(snmp::SnmpCounters),
    /// The state of the units the host named (step 49d-2), with `units`
    /// allowed and only after [`ToGhostship::UnitsWanted`]: at most
    /// [`units::MAX_UNITS`].
    Units {
        at: i64,
        units: Vec<units::Unit>,
    },
    /// One container's details, secrets hidden by rule, answering
    /// [`ToGhostship::Inspect`] (C1).
    Inspected {
        id: u64,
        details: Box<inspect::ContainerDetails>,
    },
    /// The engine's own inspect answer as JSON text, secrets hidden at
    /// every depth, answering [`ToGhostship::RawInspect`] (C5 Task 5).
    /// `cut`: long strings or lists were shortened to fit.
    RawInspected {
        id: u64,
        json: String,
        cut: bool,
    },
    /// An image answer other than plain words (search hits, a download's
    /// size or page), answering [`ToGhostship::Images`].
    Images {
        id: u64,
        done: images::ImagesDone,
    },
    /// A copy of an app's file: ready, missing or a page of it, answering
    /// [`ToGhostship::AppFiles`].
    AppFiles {
        id: u64,
        done: app_files::AppFilesDone,
    },
    /// Files an import knows, found or copied, answering
    /// [`ToGhostship::ImportFiles`].
    ImportFiles {
        id: u64,
        done: import_files::Done,
    },
    /// The machine's own templates listed, or one's text, answering
    /// [`ToGhostship::Templates`].
    Templates {
        id: u64,
        done: custom_templates::TemplatesDone,
    },
    /// The engine's events, answering [`ToGhostship::Events`]: oldest
    /// first; `cut` when older ones were left out.
    Events {
        id: u64,
        events: Vec<events::EngineEvent>,
        cut: bool,
    },
    /// What Ghostship was started with, answering [`ToGhostship::OwnFile`].
    OwnFile {
        id: u64,
        file: Box<own_file::OwnFile>,
    },
    /// The machine's engine, answering [`ToGhostship::EngineInfo`].
    EngineInfo {
        id: u64,
        info: Box<engine_info::EngineInfo>,
    },
    /// A page of an open console's output (C5 Task 8); never logged.
    TerminalOutput(terminal::TerminalOutput),
    /// A console ended, and why.
    TerminalClosed(terminal::TerminalClosed),
    /// One hidden value, answering [`ToGhostship::Reveal`] (C5 Task 7).
    /// Never kept or logged by either side.
    Revealed {
        id: u64,
        value: String,
    },
    /// A container's processes, answering [`ToGhostship::Processes`]
    /// (C5 Task 6).
    Processes {
        id: u64,
        list: processes::ProcessList,
    },
    /// A part of the host itself, answering [`ToGhostship::System`]. Never
    /// stored.
    System {
        id: u64,
        part: system::SystemPart,
    },
    /// The host's figures right now, answering [`ToGhostship::HostLive`].
    HostLive {
        id: u64,
        live: host_live::HostLive,
    },
    /// One container's use now, answering [`ToGhostship::ContainerStats`].
    ContainerStats {
        id: u64,
        live: inspect::ContainerLive,
    },
    /// One page of images, volumes and networks, answering
    /// [`ToGhostship::Storage`].
    Storage(storage::StoragePage),
    /// What a removal did, answering [`ToGhostship::Prune`] (at most
    /// [`storage::MAX_PRUNE_NAMES`] names in each list).
    Pruned {
        id: u64,
        removed: Vec<String>,
        kept: Vec<(String, String)>,
        freed: u64,
    },
    /// One page of a log search, answering [`ToGhostship::LogsRange`].
    LogsPage(logs::LogsPage),
    /// The machine's pods (Podman), answering [`ToGhostship::Pods`]: at
    /// most [`podman::MAX_PODS`].
    Pods {
        id: u64,
        pods: Vec<podman::Pod>,
    },
    /// Which containers have a newer image (C2), only after
    /// [`ToGhostship::UpdatesWanted`] and with `update` allowed: after each
    /// check, and once when wanted.
    UpdateReport(updates::UpdateReport),
    /// The machine's registry logins, never their passwords (C2): after
    /// [`ToGhostship::RegistriesWanted`] and after each change.
    Registries {
        at: i64,
        logins: Vec<registries::RegistryLogin>,
    },
    /// One page of the stacks list (C3), answering [`ToGhostship::StacksAsk`].
    Stacks(stacks::StacksPage),
    /// One page of a stack's files, answering [`ToGhostship::StackRead`].
    StackFiles(stacks::StackFilesPage),
    /// What a write or a stack action did.
    StackDone(stacks::StackDone),
}

/// The feature word for Suricata's messages in a Ghostship's Hello (step
/// 50): listed by every Ghostship that knows them, whether or not its host
/// allows `suricata`.
pub const FEATURE_SECURITY: &str = "security";

/// How often Ghostship sends a [`SecurityReport`], at most.
pub const SECURITY_REPORT_SECONDS: u64 = 10;
/// The most alerts, and repeat counts, in one report.
pub const MAX_SECURITY_EVENTS: usize = 25;
pub const MAX_SECURITY_REPEATS: usize = 100;
/// The longest text kept from Suricata (a rule's name, its category).
pub const MAX_SECURITY_TEXT: usize = 256;
/// The most alerts sent a minute; past that only a count.
pub const SECURITY_EVENTS_A_MINUTE: usize = 100;

/// What Ghostship read from Suricata's EVE log since its last report. Only
/// `alert`, `anomaly` and `stats` lines are read; only the fields below are
/// kept (no payloads, packets, web, TLS or DNS details).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecurityReport {
    /// New alerts: the first of each rule and source address in an hour.
    pub events: Vec<SecurityEvent>,
    /// Alerts seen again within the hour of their first, counted, not sent
    /// one by one: sent when their hour is up.
    pub repeats: Vec<SecurityRepeat>,
    /// Alerts past [`SECURITY_EVENTS_A_MINUTE`], only counted.
    pub more: u32,
    /// Lines refused (over 16 KB, or not JSON Ghostship would read).
    pub refused: u32,
    /// Suricata's health, about once a minute and whenever it stops or
    /// starts again.
    pub health: Option<SuricataHealth>,
}

/// An alert (a rule matched) or an anomaly (a packet Suricata found odd).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecurityKind {
    Alert,
    Anomaly,
}

/// One alert, as Suricata wrote it, cut down. Text is plain (no control
/// characters) and at most [`MAX_SECURITY_TEXT`] characters; it is still
/// untrusted, so it is escaped wherever it is shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecurityEvent {
    pub kind: SecurityKind,
    /// Suricata's time for it (seconds since 1970), or Ghostship's if it
    /// had none.
    pub at: i64,
    /// The rule's id (0 for an anomaly).
    pub signature_id: u64,
    /// The rule's name (for an anomaly, what was odd, like
    /// `decoder.ipv4.trunc_pkt`).
    pub signature: String,
    /// The rule's category (for an anomaly, its type, like `decode`).
    pub category: String,
    /// 1 is the most serious (0: none given).
    pub severity: u8,
    pub proto: String,
    /// Addresses as Ghostship read them (empty if not an address).
    pub src_ip: String,
    pub src_port: Option<u16>,
    pub dest_ip: String,
    pub dest_port: Option<u16>,
    /// The network interface it was seen on.
    pub in_iface: String,
}

/// An alert seen `times` more after the one sent, within its hour.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecurityRepeat {
    pub kind: SecurityKind,
    pub signature_id: u64,
    pub signature: String,
    pub severity: u8,
    pub src_ip: String,
    pub times: u32,
}

/// Suricata's own counters, from its latest `stats` line (they count up
/// from when Suricata started).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SuricataHealth {
    /// No `stats` line for [`SURICATA_STOPPED_SECONDS`]: Suricata stopped
    /// (or stopped writing).
    pub stopped: bool,
    /// Seconds since the last `stats` line (or since Ghostship started
    /// reading, if none came yet).
    pub quiet_seconds: i64,
    /// Seconds Suricata has been running, if it said.
    pub uptime: Option<u64>,
    /// Packets seen (the capture's count, or the decoder's).
    pub packets: u64,
    /// Packets the kernel dropped before Suricata got them.
    pub kernel_drops: u64,
    /// Packets lost in capture otherwise (interface drops and errors).
    pub capture_drops: u64,
    /// Rules loaded, if Suricata said (`stats.detect.engines`).
    pub rules_loaded: Option<u64>,
    /// Seconds since the rules were last loaded, if Suricata said.
    pub rules_age: Option<i64>,
    /// Bytes of the log Ghostship skipped because it fell too far behind
    /// (since it started reading): alerts in them were never read.
    pub skipped_bytes: u64,
}

/// Characters never kept in text from the other side, besides control
/// characters: invisible ones and those that change the direction of text
/// (shared, so Ghostship and Bottleship take out the same ones).
pub fn invisible(c: char) -> bool {
    matches!(
        u32::from(c),
        0x00AD
            | 0x034F
            | 0x061C
            | 0x180E
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2028..=0x2029
            | 0x2060..=0x2069
            | 0xFEFF
            | 0xFFF9..=0xFFFB
            | 0xE0000..=0xE007F
    )
}

/// No `stats` line this long counts as Suricata stopped.
pub const SURICATA_STOPPED_SECONDS: i64 = 5 * 60;

impl SuricataHealth {
    /// Packets dropped, as a percentage of those seen (0 when none were
    /// seen).
    pub fn dropped_percent(&self) -> f64 {
        let lost = self.kernel_drops.saturating_add(self.capture_drops);
        if self.packets == 0 {
            return 0.0;
        }
        #[allow(clippy::cast_precision_loss)]
        let percent = lost as f64 / self.packets as f64 * 100.0;
        percent.min(100.0)
    }
}

/// One device the machine's network knows: its hardware and IPv4 address,
/// as the kernel's neighbour table has them.
///
/// With `sweep` allowed, also the names the last sweep found for the address
/// (step 52, f150), each checked with [`device_name`]. An older Bottleship
/// refuses fields it doesn't know, so they are sent only after this
/// session's [`ToGhostship::NamesWanted`], and left out when there are none.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Neighbour {
    pub mac: String,
    pub ip: String,
    /// Its reverse name (PTR) from the home's DNS server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ptr: Option<String>,
    /// The name it gave for itself when asked by multicast DNS.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mdns: Option<String>,
    /// What it says it is over multicast DNS ([`kinds::KINDS`] words), sent
    /// only after this session's [`ToGhostship::KindsWanted`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kinds: Vec<String>,
}

/// The most devices one message carries.
pub const MAX_NEIGHBOURS: usize = 1000;

/// The longest device name kept from DNS, in characters (the Network page
/// shows at most this many). Longer names are dropped, not cut, so a name
/// is never shown as something it isn't.
pub const MAX_DEVICE_NAME: usize = 64;

/// The most feature words Bottleship reads from one Hello. Bottleship 0.0.6
/// and older read the first 64, so a newer word goes at the end of the list.
pub const MAX_FEATURES: usize = 96;

/// The most characters those words take, joined by commas: the room they are
/// kept in.
pub const MAX_FEATURES_LENGTH: usize = 1000;

/// In a Hello: this Ghostship runs with an older file, to be replaced by the
/// one Bottleship shows. Not a thing it can do, but this list is stored for
/// each machine already.
pub const FEATURE_OLD_FILE: &str = "old_file";

/// In a Hello: AppArmor keeps this Ghostship off a system bus it was given
/// (#683), so what goes through systemd is refused until its file has one
/// more line. Not a thing it can do, like [`FEATURE_OLD_FILE`].
pub const FEATURE_BUS_BLOCKED: &str = "apparmor_bus";

/// In a Hello: this Ghostship can send device names (step 52), once
/// Bottleship asks with [`ToGhostship::NamesWanted`].
pub const FEATURE_NAMES: &str = "names";

/// A device's name from DNS or multicast DNS, if it is a plain host name:
/// letters, digits and hyphens in dot-separated labels of 1 to 63
/// characters, no label starting or ending with a hyphen, at most
/// [`MAX_DEVICE_NAME`] characters, and not something that looks like an
/// address (an all-digit last label, or a reverse name). Lower-cased, one
/// final dot taken off. Both sides check, as names come from the network.
pub fn device_name(text: &str) -> Option<String> {
    let text = text.strip_suffix('.').unwrap_or(text);
    if text.is_empty() || text.len() > MAX_DEVICE_NAME || !text.is_ascii() {
        return None;
    }
    let name = text.to_ascii_lowercase();
    let mut last = "";
    for label in name.split('.') {
        let fits = (1..=63).contains(&label.len())
            && label
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !label.starts_with('-')
            && !label.ends_with('-');
        if !fits {
            return None;
        }
        last = label;
    }
    let looks_like_address = last.bytes().all(|b| b.is_ascii_digit())
        || name.ends_with(".in-addr.arpa")
        || name.ends_with(".ip6.arpa");
    (!looks_like_address).then_some(name)
}

/// While Ghostship couldn't reach Bottleship (for `seconds`, up to when it
/// was sent): each thing that went wrong (merged, never repeated) and
/// updates that finished. Facts only: Bottleship writes the words.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AwaySummary {
    /// Random, so a summary sent twice (its "kept" lost) is stored once.
    pub id: u64,
    /// How long Ghostship was away, to the time it sent this.
    pub seconds: i64,
    pub items: Vec<AwayItem>,
    pub updates: Vec<AwayUpdate>,
}

/// What went wrong, with the value at its worst.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum AwayKind {
    /// A disk, percent full.
    Disk { percent: f64 },
    /// A sensor, °C.
    Temperature { celsius: f32 },
    /// A container in trouble.
    Container { trouble: conditions::Trouble },
    /// Suricata alerts of one rule (step 50; the subject is the rule's
    /// name): `times` is how many.
    Intrusion {
        kind: SecurityKind,
        signature_id: u64,
        severity: u8,
    },
    /// Suricata stopped sending its health readings (step 50).
    SuricataStopped,
    /// Host watch saw something new while away (#73; the subject is the
    /// port, container or file). Held back until the Bottleship asks for
    /// host watch, so an older one never gets it.
    HostWatch { what: HostChange },
}

/// What host watch saw while away (#73).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostChange {
    /// A new listening port.
    Port,
    /// A new container.
    Container,
    /// A container newly given the machine's own powers.
    Rights,
    /// A watched file changed or appeared.
    File,
    /// A burst of failed SSH logins (`times` is the most in one count).
    Ssh,
}

/// One thing that went wrong while away.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AwayItem {
    /// The disk, sensor or container's name (or Suricata's rule).
    pub subject: String,
    /// At its worst.
    pub kind: AwayKind,
    pub worst: conditions::Level,
    /// Seconds before sending: first and last seen.
    pub first_ago: i64,
    pub last_ago: i64,
    /// How many times it was raised (it may have come and gone).
    pub times: u32,
    /// Still so when Ghostship got through.
    pub still: bool,
}

/// An update that finished while away.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AwayUpdate {
    pub container: String,
    pub outcome: UpdateOutcome,
    /// Ghostship's words for it (as in a live `Updated`).
    pub message: String,
    /// As in a live `Updated`. Sent only after [`ToGhostship::UpdateIds`]:
    /// an older Bottleship refuses a summary with a field it doesn't know.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<u64>,
}

/// The feature word of a Ghostship that says which request an update's
/// outcome ends.
pub const FEATURE_UPDATE_IDS: &str = "update_ids";

/// The most things and updates one summary carries.
pub const MAX_AWAY_ITEMS: usize = 50;
pub const MAX_AWAY_UPDATES: usize = 20;

/// What an update came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateOutcome {
    UpToDate,
    Updated,
    /// The new version failed; the old one is back.
    PutBack,
    /// Nothing changed.
    NotUpdated,
    /// It went wrong and couldn't be put back: the app may be down.
    Broken,
}

/// One log line: when (Docker's time, nanoseconds since 1970, so lines
/// written in the same second stay apart), which stream, the text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogLine {
    pub at_ns: i64,
    pub error_stream: bool,
    pub text: String,
}

/// The most lines asked for at once, and the longest line kept.
pub const MAX_LOG_LINES: u32 = 500;
pub const MAX_LOG_LINE: usize = 2048;

/// From Bottleship to Ghostship. Each carries the time it was sent.
///
/// Adjacently tagged (`{"kind": …, "body": {…}}`) so every body can refuse
/// fields it doesn't know.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "body",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum ToGhostship {
    /// Keeps the connection alive; the first one also sets the session's
    /// clock (see [`SessionClock`]).
    Ping(Ping),
    /// The machine was removed: forget the keys.
    Forget(Ping),
    /// Start, stop or restart one container (step 44b).
    Action(ActionRequest),
    /// Opens 15 minutes for changing what the machine allows, with a code
    /// from the authenticator paired with it.
    Unlock(UnlockRequest),
    /// A new allow list (only while unlocked).
    SetAllowed(AllowedRequest),
    /// A new allow list approved with a passkey (#610), no unlock needed.
    /// Only to a Ghostship listing [`passkey::FEATURE_PASSKEY`].
    ApproveAllowed(passkey::ApprovedRequest),
    /// A container's recent log lines (step 44c), with `logs` allowed.
    Logs(LogsRequest),
    /// The summary with this id is stored: Ghostship may forget it (step
    /// 44e).
    AwayKept(AwayKept),
    /// Say whether the button works here, and what the last run did: only
    /// to a Ghostship listing [`self_update::FEATURE_SELF_UPDATE`].
    SelfUpdateAsk(Ping),
    /// Update Ghostship now.
    SelfUpdate(self_update::Request),
    /// The run's outcome is stored.
    SelfUpdateKept(self_update::Kept),
    /// This machine watches Bottleship (step 44f): the alerts to send if
    /// Bottleship stops answering, and when it answers again, prepared by
    /// Bottleship (empty lists: it no longer watches).
    Watch(WatchRequest),
    /// What the machine runs, in detail (step 51), only to a Ghostship
    /// whose Hello lists [`inventory::FEATURE_INVENTORY`].
    Inventory(inventory::InventoryRequest),
    /// This Bottleship knows Suricata's messages (step 50): only to a
    /// Ghostship whose Hello lists [`FEATURE_SECURITY`], once a session.
    /// Until it comes, Ghostship sends no [`FromGhostship::Security`] and no
    /// Suricata lines in a summary of time away (an older Bottleship would
    /// end the connection on them).
    SecurityWanted(Ping),
    /// What host watch reads (step 51c), only to a Ghostship whose Hello
    /// lists [`inventory::FEATURE_HOSTWATCH`].
    HostWatch(hostwatch::HostWatchRequest),
    /// Bottleship reads device names (step 52): sent once per session, only
    /// to a Ghostship whose Hello lists [`FEATURE_NAMES`]. Until it comes in
    /// a session, Ghostship sends no `ptr` or `mdns` on its devices.
    NamesWanted(Ping),
    /// Bottleship reads device kinds: sent once per session, only to a
    /// Ghostship whose Hello lists [`kinds::FEATURE_KINDS`]. Until then
    /// Ghostship sends no `kinds` on its devices.
    KindsWanted(Ping),
    /// Bottleship reads SSH greetings: sent once per session, only to a
    /// Ghostship whose Hello lists [`services::FEATURE_GREETINGS`]. Until
    /// then Ghostship sends no `ssh` on its service check results.
    GreetingsWanted(Ping),
    /// This Bottleship reads certificates (S1): only to a Ghostship whose
    /// Hello lists [`services::FEATURE_CERTS`], once a session. Until it
    /// comes, the service check's report has no certificates.
    CertsWanted(Ping),
    /// Bottleship reads which app ports answered as their app (Scanopy
    /// port, P3b): sent once per session, only to a Ghostship whose Hello
    /// lists [`services::FEATURE_IDENTIFY`]. Until then Ghostship sends no
    /// `identified` on its service check results.
    IdentifyWanted(Ping),
    /// The last service check (step 52), only to a Ghostship whose Hello lists
    /// [`services::FEATURE_SERVICES`].
    ServicesAsk(services::ServicesAsk),
    /// The switch ports lldpd heard, only to a Ghostship whose Hello lists
    /// [`lldp::FEATURE_LLDP`].
    LldpAsk(lldp::LldpAsk),
    /// The virtual machines libvirt lists, only to a Ghostship whose Hello
    /// lists [`vms::FEATURE_VMS`].
    VmsAsk(vms::VmsAsk),
    /// The state of the sweeps, and a sweep now with `start` (Scanopy port, P3
    /// Scan). Only to a Ghostship whose Hello lists [`scan::FEATURE_SCAN`].
    ScanAsk(scan::ScanAsk),
    /// What the switches named in the host's `GHOSTSHIP_SNMP` say, only to a
    /// Ghostship whose Hello lists [`snmp::FEATURE_SNMP`].
    SnmpAsk(snmp::SnmpAsk),
    /// The bytes the switches counted on each port, only to a Ghostship
    /// whose Hello lists [`snmp::FEATURE_SNMP_COUNTERS`].
    SnmpCountersAsk(snmp::SnmpCountersAsk),
    /// Wake a device (step 52), only to a Ghostship whose Hello lists
    /// [`services::FEATURE_WAKE`].
    Wake(services::WakeRequest),
    /// Bottleship reads system services (step 49d-2): sent once per session,
    /// only to a Ghostship whose Hello lists [`units::FEATURE_UNITS`]. Until
    /// it comes, Ghostship sends no [`FromGhostship::Units`].
    UnitsWanted(Ping),
    /// Start, stop or restart a unit the host named (step 49d-2), only to a
    /// Ghostship whose Hello lists [`units::FEATURE_UNITS`].
    UnitAction(units::UnitActionRequest),
    /// One container's details (C1), only to a Ghostship whose Hello lists
    /// [`inspect::FEATURE_INSPECT`]; needs `inspect`.
    Inspect(inspect::InspectRequest),
    /// The engine's own inspect answer (C5 Task 5), only to a Ghostship
    /// whose Hello lists [`raw_inspect::FEATURE_RAW_INSPECT`]; needs `inspect`.
    RawInspect(raw_inspect::RawInspectRequest),
    /// Make a container, or make one again with new settings (C5 Task 4),
    /// only to a Ghostship whose Hello lists [`create::FEATURE_CREATE`];
    /// needs `create`. Answered once it starts; the outcome follows as
    /// [`FromGhostship::Updated`].
    ContainerCreate(Box<create::CreateRequest>),
    /// Make a container again from its own settings (C5 Task 4), like
    /// [`ToGhostship::ContainerCreate`].
    Recreate(create::RecreateRequest),
    /// Open a container's console (C5 Task 8), only to a Ghostship whose
    /// Hello lists [`terminal::FEATURE_CONSOLE`]; needs the machine-only
    /// `console`. Answered once open; output follows as
    /// [`FromGhostship::TerminalOutput`].
    TerminalOpen(terminal::TerminalOpen),
    /// The machine's engine (C5 Task 12), only to a Ghostship whose Hello
    /// lists [`engine_info::FEATURE_ENGINE_INFO`]; needs `containers`.
    EngineInfo(engine_info::EngineInfoRequest),
    /// Make a volume or a network (C5 Task 10), only to a Ghostship whose
    /// Hello lists [`storage_create::FEATURE_STORAGE_CREATE`]; needs
    /// `storage_create`.
    StorageCreate(storage_create::StorageCreateRequest),
    /// The engine's events (C5 Task 11), only to a Ghostship whose Hello
    /// lists [`events::FEATURE_EVENTS`]; needs `events`.
    Events(events::EventsRequest),
    /// Pull, name, search, save or move an image (C5 Task 9), only to a
    /// Ghostship whose Hello lists [`images::FEATURE_IMAGES`]; needs
    /// `images`.
    Images(images::ImagesRequest),
    /// Copy one known app's file to import it, only to a Ghostship whose
    /// Hello lists [`app_files::FEATURE_APP_FILES`]; needs `app_files`.
    AppFiles(app_files::AppFilesRequest),
    /// Find or copy a file an import knows by name, only to a Ghostship
    /// whose Hello lists [`import_files::FEATURE`]; needs `import_files`
    /// and the folder for it.
    ImportFiles(import_files::Request),
    /// An admin's own app templates on the machine (C5 Task 14), only to a
    /// Ghostship whose Hello lists
    /// [`custom_templates::FEATURE_CUSTOM_TEMPLATES`]; needs `stack_write`.
    Templates(custom_templates::TemplatesRequest),
    /// Typing for an open console; never logged.
    TerminalInput(terminal::TerminalInput),
    TerminalResize(terminal::TerminalResize),
    TerminalClose(terminal::TerminalClose),
    /// Make an empty pod through the engine (C5 Task 2b), only to a
    /// Ghostship whose Hello lists [`podman::FEATURE_POD_CREATE`]; needs
    /// `pods` and `create`.
    PodCreate(podman::PodCreateRequest),
    /// One hidden environment or label value (C5 Task 7), only to a
    /// Ghostship whose Hello lists [`reveal::FEATURE_REVEAL`]; needs
    /// `inspect` and the machine-only `console`.
    Reveal(reveal::RevealRequest),
    /// A container's processes (C5 Task 6), only to a Ghostship whose
    /// Hello lists [`processes::FEATURE_PROCESSES`]; needs `processes`.
    Processes(processes::ProcessesRequest),
    /// Something about the host itself (its System tab), only to a
    /// Ghostship whose Hello lists the part's feature; needs the part's own
    /// word ([`system::SystemAsk::word`]).
    System(system::SystemRequest),
    /// A change to the host itself; needs its own word and a code. Answered
    /// by a Result.
    SystemChange(host_changes::SystemChangeRequest),
    /// The host's figures right now, for the 1 minute view, only with
    /// [`host_live::FEATURE_HOST_LIVE`]; needs `stats`.
    HostLive(host_live::HostLiveRequest),
    /// One container's use now, only with
    /// [`inspect::FEATURE_CONTAINER_STATS`]; needs `containers`.
    ContainerStats(inspect::ContainerStatsRequest),
    /// Images, volumes and networks with disk use, only with
    /// [`storage::FEATURE_STORAGE`]; needs `containers`.
    Storage(storage::StorageRequest),
    /// Remove unused images, networks or volumes, only with
    /// [`storage::FEATURE_PRUNE`]; needs `prune` (volumes: `prune_volumes`).
    Prune(storage::PruneRequest),
    /// Search a container's log over a time window, only with
    /// [`logs::FEATURE_LOG_SEARCH`]; needs `logs`.
    LogsRange(logs::LogsRangeRequest),
    /// The machine's pods, only with [`podman::FEATURE_PODS`]; needs `pods`.
    Pods(podman::PodsRequest),
    /// Start, stop, restart or remove a pod, only with
    /// [`podman::FEATURE_PODS`]; needs `pods` and the action's word.
    PodAction(podman::PodActionRequest),
    /// The log and event alert rules to apply (C6), only to a Ghostship whose Hello lists
    /// [`alerts::FEATURE_ALERT_RULES`].
    WatchRules(alerts::WatchRules),
    /// What it was started with, for a new file that keeps it (#685). Only to
    /// a Ghostship whose Hello lists [`own_file::FEATURE_OWN_FILE`].
    OwnFile(own_file::OwnFileRequest),
    /// Bottleship keeps update reports (C2): sent once per session, only to
    /// a Ghostship whose Hello lists [`updates::FEATURE_UPDATE_CHECK`].
    /// Until it comes, Ghostship sends no [`FromGhostship::UpdateReport`].
    UpdatesWanted(Ping),
    /// This Bottleship shows what an update is doing (#686): to a Ghostship
    /// whose Hello lists [`progress::FEATURE_UPDATE_PROGRESS`], once a
    /// session. Until then Ghostship sends no progress.
    ProgressAsk(Ping),
    /// Bottleship reads [`AwayUpdate::request`] (sent to a Ghostship that
    /// lists [`FEATURE_UPDATE_IDS`], before anything that brings a summary).
    UpdateIds(Ping),
    /// "Check now": check for newer images, at most every
    /// [`updates::CHECK_GAP_SECONDS`]; answered with a `Result`, then a
    /// report. Needs `update`.
    CheckUpdates(updates::UpdateCheckRequest),
    /// "Check again" on a container list that couldn't be read (#520): read
    /// it now. Only to a Ghostship whose Hello lists
    /// [`trouble::FEATURE_CONTAINERS_NOW`]; needs `containers`.
    ContainersNow(trouble::ContainersNowRequest),
    /// The registry logins, once a session, only to a Ghostship whose Hello
    /// lists [`registries::FEATURE_REGISTRIES`]; needs `registries`.
    RegistriesWanted(Ping),
    /// Add or replace a registry login, checked against the registry
    /// before it is kept; needs `registries`.
    RegistryLogin(registries::RegistryLoginRequest),
    /// Forget a login Bottleship added; needs `registries`.
    RegistryForget(registries::RegistryForgetRequest),
    /// List the stacks (C3), only to a Ghostship whose Hello lists
    /// [`stacks::FEATURE_STACKS`].
    StacksAsk(stacks::StacksAsk),
    /// A stack's files in full; needs `stack_read`.
    StackRead(stacks::StackReadRequest),
    /// Write a stack; needs `stack_write`, only to a Ghostship whose Hello
    /// lists [`stacks::FEATURE_STACK_FILES`].
    StackWrite(stacks::StackWriteRequest),
    /// Act on a stack; needs `stack_write`.
    StackAct(stacks::StackActRequest),
    /// Rename or remove one container (C5 Task 2), only with
    /// [`FEATURE_MORE_ACTIONS`]; needs `rename` or `remove`.
    ContainerChange(ChangeRequest),
}

/// The watcher's alerts: the words, in Bottleship's language, and where they
/// go. Ghostship builds each request itself (fixed paths and headers), so
/// Bottleship can't make it send anything else. No places: stop watching.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WatchRequest {
    pub at: i64,
    pub down: WatchWords,
    pub back: WatchWords,
    pub to: Vec<WatchTo>,
}

/// An alert's title and message.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WatchWords {
    pub title: String,
    pub message: String,
}

/// One notification service, as the owner set it up in Bottleship.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum WatchTo {
    /// `base` is `https://ntfy.sh` (or a home address over HTTP).
    Ntfy {
        base: String,
        topic: String,
        token: Option<String>,
    },
    Gotify {
        base: String,
        token: String,
    },
    Discord {
        id: String,
        token: String,
    },
}

/// The most places a watcher alerts.
pub const MAX_WATCH_PLACES: usize = 10;

/// A home address: a private, loopback or Tailscale (CGNAT) one, or a home
/// name (no dots, or `.lan`, `.local`, `.home.arpa`, `.internal`), but not a
/// number in disguise (`134744072` is 8.8.8.8). Shared by Bottleship's own
/// alerts and the watcher.
pub fn home_host(host: &str) -> bool {
    let host = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(v4)) => {
            v4.is_private()
                || v4.is_loopback()
                || (v4.octets()[0] == 100 && (64..128).contains(&v4.octets()[1]))
        }
        Ok(std::net::IpAddr::V6(v6)) => v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00,
        Err(_) => {
            let disguised = host.bytes().all(|b| b.is_ascii_digit() || b == b'.')
                || host.starts_with("0x")
                || host.contains("0x");
            !disguised
                && !host.is_empty()
                && (!host.contains('.')
                    || [".lan", ".local", ".home.arpa", ".internal"]
                        .iter()
                        .any(|end| host.ends_with(end)))
        }
    }
}

/// What Ghostship says to a code it has seen before (a step already used).
/// Bottleship doesn't count that as a wrong code (#220).
pub const CODE_WRONG: &str = "that code isn't right";
pub const CODE_USED_ALREADY: &str = "that code was used already: wait for the next one";

/// A service's address the watcher may send to: `https://host[:port]`
/// anywhere, or `http://` to a home address. Nothing after the host (a
/// service under a sub-path isn't offered to the watcher).
pub fn watch_address_ok(base: &str) -> bool {
    let (https, rest) = if let Some(rest) = base.strip_prefix("https://") {
        (true, rest)
    } else if let Some(rest) = base.strip_prefix("http://") {
        (false, rest)
    } else {
        return false;
    };
    let authority = rest.strip_suffix('/').unwrap_or(rest);
    // Only a host and a port: user info (`[::1]@elsewhere`), a path, a query
    // or a fragment would make another reader see another host (#217).
    if authority.is_empty()
        || authority.len() > 255
        || authority.contains(['@', '/', '?', '#', '\\'])
    {
        return false;
    }
    let (host, port) = if let Some(inside) = authority.strip_prefix('[') {
        let Some((host, after)) = inside.split_once(']') else {
            return false;
        };
        // A real IPv6 address, not just hex and colons (`[abc]`, `[:]`).
        if host.parse::<std::net::Ipv6Addr>().is_err() {
            return false;
        }
        let port = match after {
            "" => None,
            after => match after.strip_prefix(':') {
                Some(port) => Some(port),
                None => return false,
            },
        };
        (host, port)
    } else {
        match authority.rsplit_once(':') {
            // A colon in the host outside brackets (`::1:80`) is no host and
            // port for hyper (#217).
            Some((host, _)) if host.contains(':') => return false,
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        }
    };
    let host_fine = !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.' || b == b':');
    let port_fine = port.is_none_or(|p| {
        p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u16>().is_ok_and(|port| port > 0)
    });
    host_fine && port_fine && (https || home_host(host))
}

/// Letters, digits, `-`, `_` and `.` (not first): topics, ids and tokens.
fn plain_word(text: &str, longest: usize) -> bool {
    !text.is_empty()
        && text.len() <= longest
        && !text.starts_with('.')
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
}

/// A service the watcher may alert: checked by Bottleship (which skips the
/// others) and again by Ghostship (which refuses a copy with any other).
pub fn watch_place_ok(to: &WatchTo) -> bool {
    match to {
        WatchTo::Ntfy { base, topic, token } => {
            watch_address_ok(base)
                && plain_word(topic, 64)
                && token.as_deref().is_none_or(|t| plain_word(t, 200))
        }
        WatchTo::Gotify { base, token } => watch_address_ok(base) && plain_word(token, 200),
        WatchTo::Discord { id, token } => {
            !id.is_empty()
                && id.len() <= 30
                && id.bytes().all(|b| b.is_ascii_digit())
                && plain_word(token, 200)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AwayKept {
    pub at: i64,
    pub id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ping {
    pub at: i64,
}

/// A Ghostship that knows Kill, Pause, Resume and HealthCheck, and the
/// rename and remove change (C5 Task 2). An older one can't read them, so
/// they are only ever sent to one that lists this.
pub const FEATURE_MORE_ACTIONS: &str = "more_actions";

/// What can be done to a container (step 44b; C5 Task 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContainerAction {
    Start,
    Stop,
    Restart,
    /// The newest image for the same tag, put back if it fails (step 44d).
    Update,
    /// Stopped at once (SIGKILL), without waiting for it to finish up.
    Kill,
    Pause,
    Resume,
    /// Its health check, run now (Podman only).
    HealthCheck,
}

impl ContainerAction {
    pub const ALL: [Self; 8] = [
        Self::Start,
        Self::Stop,
        Self::Restart,
        Self::Update,
        Self::Kill,
        Self::Pause,
        Self::Resume,
        Self::HealthCheck,
    ];

    /// Its own word, in forms and labels.
    pub fn word(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Restart => "restart",
            Self::Update => "update",
            Self::Kill => "kill",
            Self::Pause => "pause",
            Self::Resume => "resume",
            Self::HealthCheck => "healthcheck",
        }
    }

    /// The allow-list word that permits it: resuming is allowed with
    /// "pause" (one can't be had without the other).
    pub fn allow_word(self) -> &'static str {
        match self {
            Self::Resume => "pause",
            other => other.word(),
        }
    }

    pub fn from_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.word() == word)
    }

    /// Whether an older Ghostship (without [`FEATURE_MORE_ACTIONS`]) can't
    /// read it.
    pub fn is_new(self) -> bool {
        matches!(
            self,
            Self::Kill | Self::Pause | Self::Resume | Self::HealthCheck
        )
    }

    /// Whether it makes sense for a container in this state (the engine's
    /// `running`, `paused`, `exited`, ...), Portainer's rule: Stop needs a
    /// running one, Resume a paused one.
    pub fn fits(self, state: &str) -> bool {
        let running = state == "running";
        let paused = state == "paused";
        match self {
            Self::Start => !running && !paused,
            Self::Stop | Self::Kill => running || paused,
            Self::Restart | Self::Pause | Self::HealthCheck => running,
            Self::Resume => paused,
            Self::Update => true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionRequest {
    pub id: u64,
    pub at: i64,
    pub action: ContainerAction,
    /// The container's name.
    pub container: String,
}

/// A change to one container that needs more than its name (C5 Task 2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ContainerChange {
    /// A new name, by the engine's own rule (checked again on the machine).
    Rename { to: String },
    /// A stopped container; with `unnamed_volumes`, the volumes only it
    /// used and that have no name go too. Named volumes never do.
    Remove { unnamed_volumes: bool },
    /// One of [`RESTART_POLICIES`] (C5 Task 3).
    RestartPolicy { policy: String },
    /// Join a network, by its name.
    JoinNetwork { network: String },
    /// Leave a network, by its name.
    LeaveNetwork { network: String },
}

/// The restart policies a container can be given, as the engine names them.
pub const RESTART_POLICIES: [&str; 4] = ["no", "always", "unless-stopped", "on-failure"];

impl ContainerChange {
    /// The allow-list word that permits it.
    pub fn word(&self) -> &'static str {
        match self {
            Self::Rename { .. } => "rename",
            Self::Remove { .. } => "remove",
            Self::RestartPolicy { .. } | Self::JoinNetwork { .. } | Self::LeaveNetwork { .. } => {
                "reconfigure"
            }
        }
    }
}

/// A network name as the engine allows them: a letter or digit first,
/// then letters, digits and `_ . -`, at most 128.
pub fn network_name_ok(name: &str) -> bool {
    name.len() <= 128
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeRequest {
    pub id: u64,
    pub at: i64,
    /// The container's name now.
    pub container: String,
    pub change: ContainerChange,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnlockRequest {
    pub id: u64,
    pub at: i64,
    /// Six digits from the authenticator.
    pub code: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LogsRequest {
    pub id: u64,
    pub at: i64,
    pub container: String,
    /// Only lines after this time (Docker's, nanoseconds); 0 for the
    /// latest.
    pub since_ns: i64,
    /// At most this many (capped at [`MAX_LOG_LINES`]).
    pub lines: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllowedRequest {
    pub id: u64,
    pub at: i64,
    pub allowed: Vec<String>,
}

impl ToGhostship {
    pub fn at(&self) -> i64 {
        match self {
            Self::Ping(ping)
            | Self::Forget(ping)
            | Self::NamesWanted(ping)
            | Self::KindsWanted(ping)
            | Self::GreetingsWanted(ping)
            | Self::CertsWanted(ping)
            | Self::IdentifyWanted(ping)
            | Self::UnitsWanted(ping)
            | Self::UpdatesWanted(ping)
            | Self::ProgressAsk(ping)
            | Self::UpdateIds(ping)
            | Self::SelfUpdateAsk(ping)
            | Self::RegistriesWanted(ping) => ping.at,
            Self::Action(request) => request.at,
            Self::Unlock(request) => request.at,
            Self::SetAllowed(request) => request.at,
            Self::ApproveAllowed(request) => request.at,
            Self::Logs(request) => request.at,
            Self::AwayKept(kept) => kept.at,
            Self::SelfUpdate(request) => request.at,
            Self::SelfUpdateKept(kept) => kept.at,
            Self::Watch(watch) => watch.at,
            Self::Inventory(request) => request.at,
            Self::SecurityWanted(ping) => ping.at,
            Self::HostWatch(request) => request.at,
            Self::ServicesAsk(request) => request.at,
            Self::LldpAsk(request) => request.at,
            Self::VmsAsk(request) => request.at,
            Self::ScanAsk(request) => request.at,
            Self::SnmpAsk(request) => request.at,
            Self::SnmpCountersAsk(request) => request.at,
            Self::Wake(request) => request.at,
            Self::UnitAction(request) => request.at,
            Self::Inspect(request) => request.at,
            Self::RawInspect(request) => request.at,
            Self::Processes(request) => request.at,
            Self::Reveal(request) => request.at,
            Self::PodCreate(request) => request.at,
            Self::ContainerCreate(request) => request.at,
            Self::Recreate(request) => request.at,
            Self::ContainerStats(request) => request.at,
            Self::HostLive(request) => request.at,
            Self::System(request) => request.at,
            Self::SystemChange(request) => request.at,
            Self::Storage(request) => request.at,
            Self::Prune(request) => request.at,
            Self::LogsRange(request) => request.at,
            Self::Pods(request) => request.at,
            Self::PodAction(request) => request.at,
            Self::WatchRules(rules) => rules.at,
            Self::OwnFile(request) => request.at,
            Self::CheckUpdates(request) => request.at,
            Self::ContainersNow(request) => request.at,
            Self::RegistryLogin(request) => request.at,
            Self::RegistryForget(request) => request.at,
            Self::StacksAsk(request) => request.at,
            Self::StackRead(request) => request.at,
            Self::StackWrite(request) => request.at,
            Self::StackAct(request) => request.at,
            Self::ContainerChange(request) => request.at,
            Self::TerminalOpen(request) => request.at,
            Self::EngineInfo(request) => request.at,
            Self::StorageCreate(request) => request.at,
            Self::Events(request) => request.at,
            Self::Images(request) => request.at,
            Self::AppFiles(request) => request.at,
            Self::ImportFiles(request) => request.at,
            Self::Templates(request) => request.at,
            Self::TerminalInput(input) => input.at,
            Self::TerminalResize(resize) => resize.at,
            Self::TerminalClose(close) => close.at,
        }
    }

    /// The request's id, for those that are answered.
    pub fn id(&self) -> Option<u64> {
        match self {
            Self::Ping(_)
            | Self::Forget(_)
            | Self::AwayKept(_)
            | Self::Watch(_)
            | Self::SecurityWanted(_)
            | Self::NamesWanted(_)
            | Self::KindsWanted(_)
            | Self::GreetingsWanted(_)
            | Self::CertsWanted(_)
            | Self::IdentifyWanted(_)
            | Self::UnitsWanted(_)
            | Self::WatchRules(_)
            | Self::UpdatesWanted(_)
            | Self::ProgressAsk(_)
            | Self::UpdateIds(_)
            | Self::SelfUpdateAsk(_)
            | Self::SelfUpdateKept(_)
            | Self::RegistriesWanted(_)
            | Self::TerminalInput(_)
            | Self::TerminalResize(_)
            | Self::TerminalClose(_) => None,
            Self::TerminalOpen(request) => Some(request.id),
            Self::SelfUpdate(request) => Some(request.id),
            Self::EngineInfo(request) => Some(request.id),
            Self::StorageCreate(request) => Some(request.id),
            Self::Events(request) => Some(request.id),
            Self::Images(request) => Some(request.id),
            Self::AppFiles(request) => Some(request.id),
            Self::ImportFiles(request) => Some(request.id),
            Self::Templates(request) => Some(request.id),
            Self::Action(request) => Some(request.id),
            Self::Unlock(request) => Some(request.id),
            Self::SetAllowed(request) => Some(request.id),
            Self::ApproveAllowed(request) => Some(request.id),
            Self::Logs(request) => Some(request.id),
            Self::Inventory(request) => Some(request.id),
            Self::HostWatch(request) => Some(request.id),
            Self::ServicesAsk(request) => Some(request.id),
            Self::LldpAsk(request) => Some(request.id),
            Self::VmsAsk(request) => Some(request.id),
            Self::ScanAsk(request) => Some(request.id),
            Self::SnmpAsk(request) => Some(request.id),
            Self::SnmpCountersAsk(request) => Some(request.id),
            Self::Wake(request) => Some(request.id),
            Self::UnitAction(request) => Some(request.id),
            Self::Inspect(request) => Some(request.id),
            Self::RawInspect(request) => Some(request.id),
            Self::Processes(request) => Some(request.id),
            Self::Reveal(request) => Some(request.id),
            Self::PodCreate(request) => Some(request.id),
            Self::ContainerCreate(request) => Some(request.id),
            Self::Recreate(request) => Some(request.id),
            Self::ContainerStats(request) => Some(request.id),
            Self::HostLive(request) => Some(request.id),
            Self::System(request) => Some(request.id),
            Self::SystemChange(request) => Some(request.id),
            Self::Storage(request) => Some(request.id),
            Self::Prune(request) => Some(request.id),
            Self::LogsRange(request) => Some(request.id),
            Self::Pods(request) => Some(request.id),
            Self::PodAction(request) => Some(request.id),
            Self::OwnFile(request) => Some(request.id),
            Self::CheckUpdates(request) => Some(request.id),
            Self::ContainersNow(request) => Some(request.id),
            Self::RegistryLogin(request) => Some(request.id),
            Self::RegistryForget(request) => Some(request.id),
            Self::StacksAsk(request) => Some(request.id),
            Self::StackRead(request) => Some(request.id),
            Self::StackWrite(request) => Some(request.id),
            Self::StackAct(request) => Some(request.id),
            Self::ContainerChange(request) => Some(request.id),
        }
    }
}

/// Whether requests are fresh, measured against the session's own start
/// rather than the machine's clock (a Raspberry Pi without a real-time
/// clock may be hours off when it boots). Bottleship's first Ping sets the
/// difference; each later request must be within [`MAX_CLOCK_SKEW_SECONDS`]
/// of Bottleship's time as it should be now. Noise already refuses replays
/// inside a session; this refuses requests held back too long.
///
/// Measured with a monotonic clock, so neither machine's wall clock jumping
/// (a Pi setting its time from the network after it boots) matters. If
/// Bottleship's own clock jumps, its requests read as stale: the caller ends
/// the session, and the next one learns the time again.
#[derive(Debug, Clone, Copy, Default)]
pub struct SessionClock {
    /// Bottleship's time in the first request, and when it arrived here.
    start: Option<(i64, std::time::Instant)>,
}

impl SessionClock {
    /// Whether `request` is fresh. The first request seen sets the start
    /// and passes.
    pub fn is_fresh(&mut self, request: &ToGhostship) -> bool {
        self.is_fresh_at(request, std::time::Instant::now())
    }

    fn is_fresh_at(&mut self, request: &ToGhostship, arrived: std::time::Instant) -> bool {
        let at = request.at();
        match self.start {
            None => {
                self.start = Some((at, arrived));
                true
            }
            Some((first, since)) => {
                let elapsed = i64::try_from(arrived.saturating_duration_since(since).as_secs())
                    .unwrap_or(i64::MAX);
                // No overflow for a crafted `at` (#220): the distance is
                // taken without subtracting signed numbers.
                at.abs_diff(first.saturating_add(elapsed)) <= MAX_CLOCK_SKEW_SECONDS.unsigned_abs()
            }
        }
    }
}

/// What kind of machine a host is, said once in the hello. Each part is
/// empty or 0 when the host does not say.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostDetails {
    /// The distribution as the host names it ("Debian GNU/Linux 13").
    #[serde(default)]
    pub os_name: String,
    /// The processor's model name.
    #[serde(default)]
    pub cpu_model: String,
    /// How many processor packages (sockets).
    #[serde(default)]
    pub sockets: u32,
    /// How many hardware threads.
    #[serde(default)]
    pub threads: u32,
}

/// One set of readings.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Stats {
    pub at: i64,
    /// Busy share of all cores since the last reading, 0 to 100.
    pub cpu_percent: f32,
    pub cores: u32,
    pub memory_used: u64,
    pub memory_total: u64,
    pub load: [f32; 3],
    /// Memory the system holds as file cache and buffers (it gives these up
    /// when something needs the room), in bytes. Missing from an older
    /// Ghostship.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_cache: Option<u64>,
    pub uptime_seconds: u64,
    pub disks: Vec<Disk>,
    pub temperatures: Vec<Temperature>,
    /// Graphics cards (step 49d). Missing from an older Ghostship's message.
    #[serde(default)]
    pub gpus: Vec<Gpu>,
    /// Drive health from SMART (step 49d-3), read from a file the host's own
    /// timer writes. Missing from an older Ghostship's message.
    #[serde(default)]
    pub drives: Vec<Drive>,
    /// How the file those come from is. Missing from an older Ghostship, and
    /// when the host allows no `drives` or names no file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drives_read: Option<drives::DrivesRead>,
    /// The machine's own addresses (#81), so alerts can be matched to it:
    /// sent only when it allows `suricata` and is on the host's network, at
    /// most [`MAX_OWN_ADDRESSES`]. Missing from an older Ghostship.
    #[serde(default)]
    pub addresses: Vec<String>,
    /// Swap in use and in all, in bytes. Missing from an older Ghostship.
    #[serde(default)]
    pub swap_used: u64,
    #[serde(default)]
    pub swap_total: u64,
    /// Network speed per interface since the last reading (at most
    /// [`MAX_RATES`]). Missing from an older Ghostship.
    #[serde(default)]
    pub network: Vec<NetworkRate>,
    /// Disk read and write speed per physical disk since the last reading
    /// (at most [`MAX_RATES`]). Missing from an older Ghostship.
    #[serde(default)]
    pub disk_io: Vec<DiskRate>,
    /// Each running container's processor, memory and network use (at most
    /// [`MAX_USAGE`]); sent only when `containers` is allowed. Missing from
    /// an older Ghostship.
    #[serde(default)]
    pub container_usage: Vec<ContainerUsage>,
    /// Each core's busy share since the last reading, 0 to 100, in core order
    /// (at most [`MAX_CORES`]). Missing from an older Ghostship.
    #[serde(default)]
    pub cpu_cores: Vec<f32>,
    /// Each fan's speed (at most [`MAX_FANS`]). Missing from an older
    /// Ghostship.
    #[serde(default)]
    pub fans: Vec<Fan>,
    /// Each battery's charge (at most [`MAX_FANS`]). Missing from an older
    /// Ghostship.
    #[serde(default)]
    pub batteries: Vec<Battery>,
    /// Each ZFS pool and btrfs filesystem (at most [`MAX_POOLS`]). Missing
    /// from an older Ghostship.
    #[serde(default)]
    pub pools: Vec<Pool>,
    /// The newest answer of each network check the machine's owner set
    /// (at most [`MAX_CHECKS`]). Missing from an older Ghostship.
    #[serde(default)]
    pub checks: Vec<Check>,
    /// How many package updates are waiting, when the host's timer says.
    /// Missing from an older Ghostship.
    #[serde(default)]
    pub updates: Option<Updates>,
}

/// Package updates waiting on the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Updates {
    pub count: u32,
    /// Of those, how many are security updates.
    pub security: u32,
}

/// The most network checks one machine runs.
pub const MAX_CHECKS: usize = 16;

/// One network check's newest answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    pub name: String,
    /// "tcp", "http" or "dns".
    pub kind: String,
    pub ok: bool,
    /// How long the try took, in milliseconds.
    pub millis: u32,
    /// A short note: "open", "HTTP 200", the address found, or what went wrong.
    pub detail: String,
    /// How many runs in a row have failed (0 when it worked).
    pub failures: u32,
}

/// The most pools one reading carries.
pub const MAX_POOLS: usize = 16;

/// A ZFS pool or a btrfs filesystem: how healthy it says it is, and (when it
/// says) how much of it is used. `used` and `total` are 0 when unknown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pool {
    pub name: String,
    /// "zfs" or "btrfs".
    pub kind: String,
    /// ZFS's own word ("ONLINE", "DEGRADED", "FAULTED"...), or for btrfs
    /// "ONLINE", "DEGRADED" (a device is missing) or "ERRORS" (a device
    /// counted errors).
    pub health: String,
    pub used: u64,
    pub total: u64,
    /// Errors counted by the devices (btrfs only), 0 when none or unknown.
    pub errors: u64,
}

/// The most fans, and the most batteries, one reading carries.
pub const MAX_FANS: usize = 16;

/// One fan's speed in turns a minute.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fan {
    pub name: String,
    pub rpm: u32,
}

/// One battery: its charge in percent and what it is doing now ("Charging",
/// "Discharging", "Full", "Not charging", or empty when unknown).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Battery {
    pub name: String,
    pub percent: f32,
    pub state: String,
}

/// The most cores one reading carries a share for.
pub const MAX_CORES: usize = 256;

/// The most containers one reading carries use for.
pub const MAX_USAGE: usize = 50;

/// One running container's use.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContainerUsage {
    pub name: String,
    /// Share of one core's time, so 150 means one and a half cores.
    pub cpu_percent: f32,
    pub memory_used: u64,
    /// Its memory limit; 0 or the machine's memory if it has none.
    pub memory_limit: u64,
    /// Network speed in bytes a second, all its interfaces.
    pub receive: u64,
    pub send: u64,
    /// The engine gave no network count for this container (Podman does
    /// not for one on the host's network), so `receive` and `send` are not
    /// "no traffic". An older Ghostship leaves this out: false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub network_missing: bool,
    /// Disk speed in bytes a second, read and written, from the engine's
    /// block counts. None is "not reported": an older Ghostship, or an
    /// engine that gave no block counts for this container.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk_read: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk_write: Option<u64>,
}

/// The most network interfaces, or disks, one reading carries speeds for.
pub const MAX_RATES: usize = 16;

/// One network interface's speed, in bytes a second.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkRate {
    pub name: String,
    pub receive: u64,
    pub send: u64,
    /// The signal of a Wi-Fi card joined to a network, in dBm. Missing for
    /// any other interface and from an older Ghostship.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal: Option<i8>,
}

/// One disk's speed, in bytes a second.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiskRate {
    pub name: String,
    pub read: u64,
    pub write: u64,
    /// The share of the time since the last reading that the disk had work
    /// in progress, 0 to 100. Missing from an older Ghostship.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub busy: Option<f32>,
    /// How long a read or write took on average since the last reading, in
    /// milliseconds (0 when none finished). Missing from an older Ghostship.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait: Option<f32>,
}

/// The most own addresses one reading carries.
pub const MAX_OWN_ADDRESSES: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Disk {
    pub name: String,
    pub used: u64,
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Temperature {
    pub name: String,
    pub celsius: f32,
}

/// One graphics card. Anything the card or its driver doesn't say is `None`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Gpu {
    pub name: String,
    pub temperature: Option<f32>,
    /// Busy share, 0 to 100.
    pub busy_percent: Option<f32>,
    /// Video memory, in bytes.
    pub memory_used: Option<u64>,
    pub memory_total: Option<u64>,
    pub power_watts: Option<f32>,
}

/// One drive's health, from `smartctl -j -a`. Never its serial number. What
/// is not known is left out of the message (an older reader takes a missing
/// field as "not known" too).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Drive {
    /// The device, like `/dev/sda` or `/dev/nvme0`.
    pub device: String,
    pub model: String,
    /// SMART's own verdict: `Some(false)` means the drive says it is failing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power_on_hours: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capacity_bytes: Option<u64>,
    /// ATA attribute 5: sectors moved because they went bad.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reallocated: Option<u64>,
    /// ATA attribute 197: sectors waiting to be moved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending: Option<u64>,
    /// ATA attribute 198: sectors that couldn't be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uncorrectable: Option<u64>,
    /// NVMe: the drive's critical warning bits (0: none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub critical_warning: Option<u8>,
    /// NVMe: how worn it is, as the drive counts it (100 is its rated life).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wear_percent: Option<u8>,
    /// NVMe: spare capacity left, 0 to 100.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub available_spare: Option<u8>,
    /// NVMe: media and data integrity errors.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_errors: Option<u64>,
    /// The drive's firmware version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firmware: Option<String>,
    /// Turns a minute; 0 for a drive that says it has no platters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<u32>,
    /// Its size, as smartctl words it ("3.5 inches").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form_factor: Option<String>,
    /// "ATA", "SCSI", "SAS" or "NVMe".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<String>,
    /// The speed of its connection now, and the most it can do, as smartctl
    /// words them ("6.0 Gb/s").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_most: Option<String>,
    /// How many seconds before this reading the drive itself was read. A
    /// sleeping drive is not woken, so this can be long.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub age: Option<u64>,
    /// `attributes` is not the whole table this time, only the rows that say
    /// the drive is failing or one to watch (a host with many drives sends
    /// the tables in turns).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub partial: bool,
    /// The drive's SMART attribute table (ATA), health log (NVMe) or error
    /// counters (SCSI), as smartctl lists it. Left out when there is none, and an older
    /// Bottleship ignores the field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attributes: Vec<Attribute>,
}

/// The most attributes kept for one drive.
pub const MAX_ATTRIBUTES: usize = 64;
/// The most attributes kept for all drives of one report (a report is at
/// most [`MAX_MESSAGE`] bytes).
pub const MAX_ATTRIBUTES_TOTAL: usize = 300;

/// One SMART attribute of one drive. ATA drives give `id`, a normalised
/// `value`, the `worst` it has been and a `threshold`; NVMe gives its health
/// log's numbers, and SCSI its error counters, by name only (id 0).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attribute {
    /// The attribute's number (ATA), or 0.
    pub id: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worst: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threshold: Option<u32>,
    /// The raw number the drive keeps.
    pub raw: u64,
    /// How smartctl writes the raw value, when that is not just the number
    /// (some drives pack several counters into one: "0 0 0"). Shown as given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_text: Option<String>,
    /// The drive says this attribute has failed (or did, once).
    pub failed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Container {
    pub name: String,
    pub image: String,
    /// running, exited, …
    pub state: String,
    /// "Up 3 hours", as Docker says it.
    pub status: String,
    /// healthy, unhealthy, starting, or none.
    pub health: Option<String>,
    /// "0.0.0.0:8096->8096/tcp" and the like.
    pub ports: Vec<String>,
    /// Ghostship, Bottleship, Caddy or labelled `ghostship.protected` (C2):
    /// never stopped, updated or removed from Bottleship. Left out when
    /// false, so an older Bottleship reads the list as before.
    #[serde(default, skip_serializing_if = "updates::is_false")]
    pub protected: bool,
    /// Its Dozzle-style labels (C6 Task 9): only [`labels::KEYS`], as (key, value). Left out
    /// when there are none; an older Bottleship ignores the field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<(String, String)>,
    /// The engine says the kernel killed it for running out of memory
    /// (`State.OOMKilled`). Only read for a stopped container that exited with
    /// 137; left out when false, so an older Bottleship reads the list as before.
    #[serde(default, skip_serializing_if = "updates::is_false")]
    pub oom_killed: bool,
    /// The Podman pod it is in, by name. Left out when it is in none, on
    /// Docker, and while Podman hasn't said, so an older Bottleship reads the
    /// list as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pod: Option<String>,
}

impl Container {
    /// One of its passed-on labels ([`labels::KEYS`]).
    pub fn label(&self, key: &str) -> Option<&str> {
        labels::get(&self.labels, key)
    }
}

/// Bytes as base64 in JSON (keys are short; no extra crate for it).
mod bytes {
    use serde::{Deserialize, Deserializer, Serializer};

    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    pub fn serialize<S: Serializer>(value: &[u8], to: S) -> Result<S::Ok, S::Error> {
        let mut out = String::with_capacity(value.len().div_ceil(3) * 4);
        for chunk in value.chunks(3) {
            let b = [
                chunk.first().copied().unwrap_or(0),
                chunk.get(1).copied().unwrap_or(0),
                chunk.get(2).copied().unwrap_or(0),
            ];
            let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
            for (i, shift) in [18, 12, 6, 0].into_iter().enumerate() {
                if i <= chunk.len() {
                    let index = usize::try_from((n >> shift) & 63).unwrap_or(0);
                    out.push(char::from(TABLE.get(index).copied().unwrap_or(b'A')));
                } else {
                    out.push('=');
                }
            }
        }
        to.serialize_str(&out)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(from)?;
        let mut out = Vec::with_capacity(text.len() / 4 * 3);
        let mut bits: u32 = 0;
        let mut count = 0;
        for c in text.bytes().filter(|c| *c != b'=') {
            let value = TABLE
                .iter()
                .position(|t| *t == c)
                .ok_or_else(|| serde::de::Error::custom("not base64"))?;
            bits = (bits << 6) | u32::try_from(value).unwrap_or(0);
            count += 6;
            if count >= 8 {
                count -= 8;
                out.push(u8::try_from((bits >> count) & 0xff).unwrap_or(0));
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn keeps_mark_goes_over_the_wire_by_the_name_nightlies_use() {
        let text = r#"{"kind":"updated","container":"web","outcome":"updated","message":"","same_image":true}"#;
        let read: FromGhostship = serde_json::from_str(text).unwrap();
        assert!(matches!(
            read,
            FromGhostship::Updated {
                keeps_mark: true,
                ..
            }
        ));
        assert!(
            serde_json::to_string(&read)
                .unwrap()
                .contains("\"same_image\":true")
        );
    }

    #[test]
    fn a_container_list_can_carry_why_it_failed_and_older_ones_still_read() {
        // Without a problem nothing extra is sent, so an older Bottleship
        // reads it as before.
        let plain = FromGhostship::Containers {
            at: 1,
            containers: Vec::new(),
            problem: None,
        };
        assert_eq!(
            serde_json::to_string(&plain).unwrap(),
            r#"{"kind":"containers","at":1,"containers":[]}"#
        );
        // An older Ghostship's message has no field.
        let old: FromGhostship =
            serde_json::from_str(r#"{"kind":"containers","at":1,"containers":[]}"#).unwrap();
        assert_eq!(old, plain);
        let sad = FromGhostship::Containers {
            at: 2,
            containers: Vec::new(),
            problem: Some("no socket".into()),
        };
        let back: FromGhostship =
            serde_json::from_str(&serde_json::to_string(&sad).unwrap()).unwrap();
        assert_eq!(back, sad);
    }

    #[test]
    fn device_names_are_plain_host_names() {
        assert_eq!(device_name("NAS.home.").as_deref(), Some("nas.home"));
        assert_eq!(
            device_name("sams-laptop.local").as_deref(),
            Some("sams-laptop.local")
        );
        assert_eq!(device_name("printer").as_deref(), Some("printer"));
        let longest = ["a".repeat(31), ".".into(), "b".repeat(32)].concat();
        assert_eq!(device_name(&longest).as_deref(), Some(longest.as_str()));
        for bad in [
            "",
            ".",
            "a..b",
            ".nas",
            "-nas.home",
            "nas-.home",
            "nas home",
            "nas_box.home",
            "nas.home\n",
            "nás.home",
            "<b>nas</b>",
            "nas.home\u{202e}",
            "192.168.1.5",
            "5.1.168.192.in-addr.arpa",
            "1.0.0.0.ip6.arpa",
            &"a".repeat(MAX_DEVICE_NAME + 1),
            &["b".repeat(64), ".home".into()].concat(),
        ] {
            assert_eq!(device_name(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn neighbours_without_names_look_as_before() {
        // A message with no names is what a Bottleship before step 52 reads.
        let plain = Neighbour {
            mac: "aa:bb:cc:00:11:22".into(),
            ip: "192.168.104.5".into(),
            ..Neighbour::default()
        };
        assert_eq!(
            serde_json::to_string(&plain).unwrap(),
            r#"{"mac":"aa:bb:cc:00:11:22","ip":"192.168.104.5"}"#
        );
        // An older Ghostship's message is still read.
        let old: Neighbour =
            serde_json::from_str(r#"{"mac":"aa:bb:cc:00:11:22","ip":"192.168.104.5"}"#).unwrap();
        assert_eq!(old, plain);
        // Names travel when found.
        let named: Neighbour = serde_json::from_str(
            r#"{"mac":"aa:bb:cc:00:11:22","ip":"192.168.104.5","ptr":"nas.home","mdns":"nas.local"}"#,
        )
        .unwrap();
        assert_eq!(named.ptr.as_deref(), Some("nas.home"));
        assert_eq!(named.mdns.as_deref(), Some("nas.local"));
        // Anything else is still refused.
        assert!(
            serde_json::from_str::<Neighbour>(
                r#"{"mac":"aa:bb:cc:00:11:22","ip":"192.168.104.5","owner":"x"}"#
            )
            .is_err()
        );
    }

    /// What a Bottleship from before step 52 does with a named neighbour:
    /// refuses it (so Bottleship must be updated before Ghostship).
    #[test]
    fn an_older_bottleship_refuses_names() {
        #[derive(Debug, Deserialize)]
        #[serde(deny_unknown_fields)]
        #[allow(dead_code)]
        struct OldNeighbour {
            mac: String,
            ip: String,
        }
        let plain = serde_json::to_string(&Neighbour {
            mac: "aa:bb:cc:00:11:22".into(),
            ip: "192.168.104.5".into(),
            ..Neighbour::default()
        })
        .unwrap();
        assert!(serde_json::from_str::<OldNeighbour>(&plain).is_ok());
        let named = serde_json::to_string(&Neighbour {
            mac: "aa:bb:cc:00:11:22".into(),
            ip: "192.168.104.5".into(),
            ptr: Some("nas.home".into()),
            mdns: None,
            kinds: Vec::new(),
        })
        .unwrap();
        assert!(serde_json::from_str::<OldNeighbour>(&named).is_err());
        // Kinds too: hence KindsWanted.
        let kinded = serde_json::to_string(&Neighbour {
            mac: "aa:bb:cc:00:11:22".into(),
            ip: "192.168.104.5".into(),
            kinds: vec!["printer".into()],
            ..Neighbour::default()
        })
        .unwrap();
        assert!(serde_json::from_str::<OldNeighbour>(&kinded).is_err());
    }

    fn intro(keys: &Keypair) -> GhostshipIntro {
        GhostshipIntro {
            public_key: keys.public.to_vec(),
            hostname: "pi-hole".into(),
            version: "0.1.0".into(),
        }
    }

    #[test]
    fn codes_read_as_typed() {
        let code = PairingCode::from_random(&[0xa5; 10]);
        let shown = code.shown();
        assert_eq!(shown.len(), 19, "{shown}");
        assert_eq!(PairingCode::parse(&shown), Some(code.clone()));
        assert_eq!(
            PairingCode::parse(&shown.to_lowercase().replace('-', " ")),
            Some(code.clone())
        );
        assert_eq!(
            PairingCode::parse("0O1I-L000-0000-0000"),
            PairingCode::parse("0011-1000-0000-0000")
        );
        assert_eq!(PairingCode::parse("TOO-SHORT"), None);
        assert_eq!(
            PairingCode::parse("UUUU-0000-0000-0000"),
            None,
            "U isn't in the alphabet"
        );
        assert_ne!(
            PairingCode::from_random(&[1; 10]).psk().unwrap(),
            PairingCode::from_random(&[2; 10]).psk().unwrap()
        );
    }

    #[test]
    fn pairing_works_with_the_code_and_fails_without_it() {
        let ghost = Keypair::generate().unwrap();
        let bottle = Keypair::generate().unwrap();
        let code = PairingCode::from_random(&[7; 10]);
        let answer = BottleshipIntro {
            public_key: bottle.public.to_vec(),
            machine: "m1".into(),
        };
        let (started, first) = pair_start(&code, &intro(&ghost)).unwrap();
        let hello = pair_hello(&first).unwrap();
        assert_eq!(hello.code_id, code.id());
        let (heard, reply) = pair_answer(&code.psk().unwrap(), &hello, &answer).unwrap();
        assert_eq!(heard, intro(&ghost));
        assert_eq!(started.finish(&reply).unwrap(), answer);

        // The wrong secret (same id): Bottleship refuses, and so would Ghostship.
        let wrong = PairingCode::parse(&format!("{}-0000-0000-0000", code.id())).unwrap();
        assert_eq!(
            pair_answer(&wrong.psk().unwrap(), &hello, &answer).unwrap_err(),
            ChannelError::NotTrusted
        );
        let (started, first) = pair_start(&code, &intro(&ghost)).unwrap();
        let (_, reply) =
            pair_answer(&code.psk().unwrap(), &pair_hello(&first).unwrap(), &answer).unwrap();
        let mut changed = reply.clone();
        if let Some(last) = changed.last_mut() {
            *last ^= 1;
        }
        assert_eq!(
            started.finish(&changed).unwrap_err(),
            ChannelError::NotTrusted
        );
    }

    #[test]
    fn sessions_need_the_paired_keys_and_refuse_replays() {
        let ghost = Keypair::generate().unwrap();
        let bottle = Keypair::generate().unwrap();
        let stranger = Keypair::generate().unwrap();

        let (started, first) = session_start("m1", &ghost, &bottle.public).unwrap();
        let hello = session_hello(&first).unwrap();
        assert_eq!(hello.machine, "m1");
        let (mut bottle_side, reply) = session_answer(&hello, &bottle, &ghost.public).unwrap();
        let mut ghost_side = started.finish(&reply).unwrap();

        let sealed = bottle_side
            .seal(&ToGhostship::Ping(Ping { at: 5 }))
            .unwrap();
        assert_eq!(
            ghost_side.open::<ToGhostship>(&sealed).unwrap(),
            ToGhostship::Ping(Ping { at: 5 })
        );
        // The same message again: refused.
        assert!(ghost_side.open::<ToGhostship>(&sealed).is_err());
        let stats = FromGhostship::Stats(Stats {
            at: 9,
            cores: 4,
            ..Stats::default()
        });
        let sealed = ghost_side.seal(&stats).unwrap();
        assert_eq!(bottle_side.open::<FromGhostship>(&sealed).unwrap(), stats);

        // Someone without Ghostship's key can't connect as it.
        let (_, first) = session_start("m1", &stranger, &bottle.public).unwrap();
        assert!(session_answer(&session_hello(&first).unwrap(), &bottle, &ghost.public).is_err());
        // Nor can someone pretend to be Bottleship: without its key, the
        // first message can't even be read.
        let (_, first) = session_start("m1", &ghost, &bottle.public).unwrap();
        assert!(session_answer(&session_hello(&first).unwrap(), &stranger, &ghost.public).is_err());
    }

    #[test]
    fn readings_without_gpus_still_read_and_gpus_survive_a_round_trip() {
        let old = r#"{"at":1,"cpu_percent":0.0,"cores":1,"memory_used":0,"memory_total":0,"load":[0.0,0.0,0.0],"uptime_seconds":0,"disks":[],"temperatures":[]}"#;
        let stats: Stats = serde_json::from_str(old).unwrap();
        assert!(stats.gpus.is_empty());
        let with = Stats {
            gpus: vec![Gpu {
                name: "Card".into(),
                temperature: Some(43.0),
                busy_percent: None,
                memory_used: Some(1),
                memory_total: Some(2),
                power_watts: Some(12.5),
            }],
            ..Stats::default()
        };
        let json = serde_json::to_string(&with).unwrap();
        assert_eq!(serde_json::from_str::<Stats>(&json).unwrap(), with);
        // An older reader would ignore the new field: no field is refused as
        // unknown, so the same holds the other way for a future one.
        let extra = json.replacen('{', r#"{"future":1,"#, 1);
        assert_eq!(serde_json::from_str::<Stats>(&extra).unwrap(), with);
    }

    #[test]
    fn a_derived_key_works_like_a_generated_one() {
        let random = Keypair::generate().unwrap();
        assert_eq!(Keypair::from_private(random.private).public, random.public);
        let bottle = Keypair::from_private([9; KEY_LEN]);
        let ghost = Keypair::generate().unwrap();
        let (started, first) = session_start("m1", &ghost, &bottle.public).unwrap();
        let (_, reply) =
            session_answer(&session_hello(&first).unwrap(), &bottle, &ghost.public).unwrap();
        assert!(started.finish(&reply).is_ok());
    }

    #[test]
    fn weak_keys_and_other_machines_ids_are_refused() {
        assert_eq!(key(&[0; KEY_LEN]).unwrap_err(), ChannelError::BadKey);
        let mut one = [0; KEY_LEN];
        one[0] = 1;
        assert_eq!(key(&one).unwrap_err(), ChannelError::BadKey);
        assert!(key(&Keypair::generate().unwrap().public).is_ok());
        // The same key with its top bit set: another spelling, refused.
        let mut other_spelling = Keypair::generate().unwrap().public;
        other_spelling[31] |= 0x80;
        assert_eq!(key(&other_spelling).unwrap_err(), ChannelError::BadKey);
        for _ in 0..50 {
            assert!(key(&Keypair::generate().unwrap().public).is_ok());
        }
        // The machine id is part of the handshake: rewritten on the way, it
        // fails even with the right keys.
        let ghost = Keypair::generate().unwrap();
        let bottle = Keypair::generate().unwrap();
        let (_, first) = session_start("m1", &ghost, &bottle.public).unwrap();
        let mut hello = session_hello(&first).unwrap();
        hello.machine = "m2".into();
        assert!(session_answer(&hello, &bottle, &ghost.public).is_err());
    }

    #[test]
    fn requests_out_of_time_are_refused() {
        // Measured from the session's start, whatever either wall clock says.
        let start = std::time::Instant::now();
        let mut clock = SessionClock::default();
        assert!(clock.is_fresh_at(&ToGhostship::Ping(Ping { at: 10_000 }), start));
        let later = start + std::time::Duration::from_secs(100);
        assert!(clock.is_fresh_at(&ToGhostship::Forget(Ping { at: 10_100 }), later));
        // Held back more than two minutes: refused.
        let much_later = start + std::time::Duration::from_secs(300);
        assert!(!clock.is_fresh_at(&ToGhostship::Forget(Ping { at: 10_100 }), much_later));
        assert!(!clock.is_fresh_at(&ToGhostship::Forget(Ping { at: 10_400 }), later));
        // Extreme times are refused, not wrapped around (#220).
        assert!(!clock.is_fresh_at(&ToGhostship::Forget(Ping { at: i64::MIN }), later));
        assert!(!clock.is_fresh_at(&ToGhostship::Forget(Ping { at: i64::MAX }), later));
    }

    #[test]
    fn the_watcher_sends_only_to_a_host_and_port() {
        for good in [
            "https://ntfy.sh",
            "https://ntfy.example.com:8443/",
            "http://192.168.1.5:8080",
            "http://[::1]",
            "http://[fd00::5]:80",
            "http://gotify.lan",
        ] {
            assert!(watch_address_ok(good), "{good}");
        }
        // #217: user info, paths, queries and odd ports.
        for bad in [
            "http://[::1]@external.example:8080",
            "http://192.168.1.5@external.example",
            "http://[::1]x",
            "http://[::1]/path?x",
            "http://[::1]?x",
            "http://gotify.lan/#x",
            "http://gotify.lan\\@external.example",
            "http://gotify.lan:0",
            "http://gotify.lan:99999",
            "http://gotify.lan:",
            "http://external.example",
            // A bare IPv6 address: hyper refuses it, so it would never send.
            "http://::1:80",
            "http://::1",
            "https://fd00::5:443",
            // Brackets hold an IPv6 address, nothing else.
            "http://[abc]",
            "http://[:]",
            "https://[1]",
        ] {
            assert!(!watch_address_ok(bad), "{bad}");
        }
    }

    #[test]
    fn new_actions_have_words_and_follow_the_state() {
        for action in ContainerAction::ALL {
            assert_eq!(ContainerAction::from_word(action.word()), Some(action));
            assert!(ALLOW_WORDS.contains(&action.allow_word()), "{action:?}");
        }
        // Resuming comes with pausing.
        assert_eq!(ContainerAction::Resume.allow_word(), "pause");
        // Stop needs a running one, Resume a paused one.
        assert!(!ContainerAction::Stop.fits("exited"));
        assert!(ContainerAction::Kill.fits("paused"));
        assert!(ContainerAction::Resume.fits("paused"));
        assert!(!ContainerAction::Resume.fits("running"));
        assert!(!ContainerAction::Pause.fits("paused"));
        assert!(!ContainerAction::Start.fits("paused"));
        assert!(ContainerAction::Update.fits("exited"));
        // Only the four old ones go to an older Ghostship.
        let old: Vec<_> = ContainerAction::ALL
            .into_iter()
            .filter(|action| !action.is_new())
            .collect();
        assert_eq!(old.len(), 4);
    }

    #[test]
    fn requests_refuse_unknown_fields_and_actions_read_back() {
        let action = ToGhostship::Action(ActionRequest {
            id: 7,
            at: 1,
            action: ContainerAction::Restart,
            container: "sonarr".into(),
        });
        let json = serde_json::to_string(&action).unwrap();
        assert_eq!(serde_json::from_str::<ToGhostship>(&json).unwrap(), action);
        let extra = json.replace("\"container\"", "\"mount\":\"/\",\"container\"");
        assert!(
            serde_json::from_str::<ToGhostship>(&extra).is_err(),
            "{extra}"
        );
        let unknown = r#"{"kind":"exec","body":{"id":1,"at":1,"command":"sh"}}"#;
        assert!(serde_json::from_str::<ToGhostship>(unknown).is_err());
        assert_eq!(
            ContainerAction::from_word("restart"),
            Some(ContainerAction::Restart)
        );
        assert_eq!(ContainerAction::from_word("exec"), None);
    }

    #[test]
    fn keys_go_through_json_unchanged() {
        let keys = Keypair::generate().unwrap();
        for length in 0..40 {
            let intro = GhostshipIntro {
                public_key: keys.public.iter().copied().cycle().take(length).collect(),
                hostname: String::new(),
                version: String::new(),
            };
            let json = serde_json::to_string(&intro).unwrap();
            assert_eq!(
                serde_json::from_str::<GhostshipIntro>(&json).unwrap(),
                intro
            );
        }
    }

    #[test]
    fn security_reports_go_over_the_channel_and_refuse_extra_fields() {
        let report = FromGhostship::Security(SecurityReport {
            more: 2,
            health: Some(SuricataHealth::default()),
            ..SecurityReport::default()
        });
        let text = serde_json::to_string(&report).unwrap();
        assert_eq!(
            serde_json::from_str::<FromGhostship>(&text).unwrap(),
            report
        );
        let extra = text.replacen(r#""more""#, r#""payload":1,"more""#, 1);
        assert!(serde_json::from_str::<FromGhostship>(&extra).is_err());
        let kind = serde_json::to_string(&AwayKind::SuricataStopped).unwrap();
        assert_eq!(
            serde_json::from_str::<AwayKind>(&kind).unwrap(),
            AwayKind::SuricataStopped
        );
    }

    #[test]
    fn allow_words_fit_in_a_bit_set_and_are_not_repeated() {
        assert!(ALLOW_WORDS.len() <= 64);
        for (n, word) in ALLOW_WORDS.iter().enumerate() {
            assert!(!ALLOW_WORDS[n + 1..].contains(word), "{word} twice");
        }
    }

    #[test]
    fn an_older_hello_without_features_still_reads() {
        let old = r#"{"kind":"hello","version":"0.1.0","hostname":"pi","os":"Linux","arch":"aarch64","allowed":["stats"]}"#;
        let FromGhostship::Hello { features, .. } = serde_json::from_str(old).unwrap() else {
            panic!("a hello")
        };
        assert!(features.is_empty());
        let wanted = ToGhostship::SecurityWanted(Ping { at: 5 });
        let text = serde_json::to_string(&wanted).unwrap();
        assert_eq!(serde_json::from_str::<ToGhostship>(&text).unwrap(), wanted);
        assert_eq!(wanted.at(), 5);
        assert_eq!(wanted.id(), None);
    }

    #[test]
    fn unit_messages_round_trip_and_refuse_extra_fields() {
        let wanted = ToGhostship::UnitsWanted(Ping { at: 7 });
        let text = serde_json::to_string(&wanted).unwrap();
        assert_eq!(serde_json::from_str::<ToGhostship>(&text).unwrap(), wanted);
        assert_eq!((wanted.at(), wanted.id()), (7, None));
        let act = ToGhostship::UnitAction(units::UnitActionRequest {
            id: 3,
            at: 9,
            action: units::UnitAction::Stop,
            unit: "jellyfin.service".into(),
        });
        let text = serde_json::to_string(&act).unwrap();
        assert_eq!(serde_json::from_str::<ToGhostship>(&text).unwrap(), act);
        assert_eq!((act.at(), act.id()), (9, Some(3)));
        let extra = text.replacen(r#""unit""#, r#""force":true,"unit""#, 1);
        assert!(serde_json::from_str::<ToGhostship>(&extra).is_err());
        let report = FromGhostship::Units {
            at: 5,
            units: vec![units::Unit {
                name: "caddy.service".into(),
                description: "Caddy".into(),
                load: "loaded".into(),
                active: "active".into(),
                sub: "running".into(),
                since: 100,
            }],
        };
        let text = serde_json::to_string(&report).unwrap();
        assert_eq!(
            serde_json::from_str::<FromGhostship>(&text).unwrap(),
            report
        );
    }
}
