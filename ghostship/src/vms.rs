//! The virtual machines of a libvirt host (Scanopy port, S4): with `vms` in
//! the host's own `GHOSTSHIP_ALLOW` (Bottleship can't turn it on), Ghostship
//! asks the host's libvirt which machines it has, read only, and sends each
//! one's name, state, size and network cards' hardware addresses. Nothing is
//! started, stopped or changed.
//!
//! It talks libvirt's own protocol over libvirt's **read-only** Unix socket
//! (`/run/libvirt/libvirt-sock-ro`, or `virtqemud-sock-ro` with libvirt's
//! split daemons; `GHOSTSHIP_LIBVIRT_SOCKET` names another), with no SSH and
//! no `virsh`, so the image needs nothing but that socket. In a container the
//! host mounts the socket in; the guide says how. The connection itself is
//! opened read only too (`VIR_CONNECT_RO`), so libvirt refuses anything but
//! reading even if a call were wrong. The only calls are listing the
//! machines, reading each one's info and reading its XML (for its cards'
//! hardware addresses).
//!
//! Addresses and the guest agent are not asked: libvirt refuses every
//! question about a machine's addresses on a read-only connection (checked
//! against libvirt 11.3: "read only access prevents
//! virDomainInterfaceAddresses"), and that refusal is the point of the
//! socket. So no address, operating system or host name is sent; Bottleship
//! finds a machine's address by its cards' hardware addresses among the
//! devices it already knows, as Scanopy joins a machine to its swept host.
//!
//! The library is `libvirt-pure` (libvirt's protocol, generated from
//! libvirt's own protocol files). Reading its source showed that the task it
//! starts for a connection holds the connection open for ever (its channel
//! sender is inside the `Arc` the task owns), so a connection can't be
//! closed from the outside. Each read therefore runs on a runtime of its
//! own that is dropped afterwards, which ends the task and closes the socket.
//! Every call has a time limit, and so has the whole read.
//!
//! The listing and the reading of a machine's XML follow Scanopy's
//! `daemon/discovery/integration/libvirt` and `.../hypervisor`
//! (<https://github.com/scanopy/scanopy>, 0.20.5, read at commit `0b6e79d`;
//! copyright (C) 2025 mayanayza as its LICENSE.md names it; AGPL-3.0-only,
//! the same licence as this crate). Changes: libvirt's protocol instead of
//! `virsh` over SSH, read only always (so no guest-agent reads and no
//! operating system or host name), and only a name, state, size and hardware
//! addresses are kept.

use std::future::Future;
use std::time::Duration;

use ghostship_proto::vms::{MAX_VMS, Vm, VmState, checked};
use libvirt_pure::{
    AuthType, ConnectListAllDomainsArgs, ConnectOpenArgs, Connection, DomainGetInfoArgs,
    DomainGetXmlDescArgs, GeneratedClient, NonnullDomain,
};

/// libvirt's two names for its read-only socket: the one daemon, and the
/// split daemons' QEMU one.
const SOCKETS: [&str; 2] = [
    "/run/libvirt/libvirt-sock-ro",
    "/run/libvirt/virtqemud-sock-ro",
];
/// `VIR_CONNECT_RO`.
const READ_ONLY: u32 = 1;
/// One call, and the whole read.
const CALL_LIMIT: Duration = Duration::from_secs(5);
const READ_LIMIT: Duration = Duration::from_secs(30);
/// A machine's XML is a few kilobytes; more than this is not read.
const MAX_XML: usize = 256 * 1024;

/// Whether the host allows it.
pub fn allowed(settings: &crate::config::Settings) -> bool {
    settings.allows("vms")
}

/// The sockets to try, in order: the one the host named, or both of
/// libvirt's own.
pub fn sockets() -> Vec<String> {
    match std::env::var("GHOSTSHIP_LIBVIRT_SOCKET") {
        Ok(path) if !path.trim().is_empty() => vec![path.trim().to_string()],
        _ => SOCKETS.iter().map(|path| (*path).to_string()).collect(),
    }
}

/// What libvirt lists now, or `None` if it couldn't be asked (no socket,
/// refused, too slow). Blocks for up to [`READ_LIMIT`]; run it where
/// blocking is fine.
pub fn read() -> Option<Vec<Vm>> {
    // A runtime of its own, dropped at the end: see the top of this file.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    let found = runtime.block_on(async {
        for path in sockets() {
            if !std::path::Path::new(&path).exists() {
                continue;
            }
            let read = tokio::time::timeout(READ_LIMIT, read_from(&path)).await;
            if let Ok(Some(vms)) = read {
                return Some(vms);
            }
        }
        None
    });
    // Ends the connection task and closes the socket.
    runtime.shutdown_timeout(Duration::from_secs(1));
    found
}

/// The disks of the host its machines use, running or not: each machine's
/// name and the device as its settings name it. Empty when the host has no
/// libvirt socket for Ghostship; `None` when one is there but didn't say it
/// all. Blocks like [`read`].
pub fn disks() -> Option<Vec<(String, String)>> {
    let found: Vec<String> = sockets()
        .into_iter()
        .filter(|path| std::path::Path::new(path).exists())
        .collect();
    if found.is_empty() {
        return Some(Vec::new());
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    let disks = runtime.block_on(async {
        for path in found {
            if let Ok(Some(disks)) = tokio::time::timeout(READ_LIMIT, disks_from(&path)).await {
                return Some(disks);
            }
        }
        None
    });
    runtime.shutdown_timeout(Duration::from_secs(1));
    disks
}

async fn disks_from(path: &str) -> Option<Vec<(String, String)>> {
    let rpc = open(path).await?;
    let listed = step(
        "list of machines",
        rpc.connect_list_all_domains(ConnectListAllDomainsArgs {
            need_results: 1,
            flags: 0,
        }),
    )
    .await?;
    let mut found = Vec::new();
    // One that can't be read could be the one that has the disk.
    for domain in listed.domains {
        let described = step(
            "settings of a machine",
            rpc.domain_get_xml_desc(DomainGetXmlDescArgs {
                dom: domain.clone(),
                flags: 0,
            }),
        )
        .await?;
        for device in disks_of(&described.xml)? {
            found.push((domain.name.clone(), device));
        }
    }
    Some(found)
}

/// The host's own devices among a machine's disks
/// (`domain/devices/disk/source`, `dev` or a `file` under `/dev`), with those
/// an overlay is laid over (`backingStore`). `None` for a document that can't
/// be read.
pub fn disks_of(xml: &str) -> Option<Vec<String>> {
    if xml.len() > MAX_XML {
        return None;
    }
    let options = roxmltree::ParsingOptions {
        allow_dtd: false,
        ..roxmltree::ParsingOptions::default()
    };
    let document = roxmltree::Document::parse_with_options(xml, options).ok()?;
    let root = document.root_element();
    if root.tag_name().name() != "domain" {
        return None;
    }
    Some(
        root.children()
            .filter(|node| node.has_tag_name("devices"))
            .flat_map(|devices| devices.children().filter(|node| node.has_tag_name("disk")))
            .flat_map(|disk| {
                disk.descendants()
                    .filter(|node| node.has_tag_name("source"))
            })
            .filter_map(|source| source.attribute("dev").or_else(|| source.attribute("file")))
            .filter(|path| path.starts_with("/dev/"))
            .map(ToString::to_string)
            .collect(),
    )
}

/// One call, within its time limit; any failure is `None`.
async fn within<T, E>(call: impl Future<Output = Result<T, E>>) -> Option<T> {
    tokio::time::timeout(CALL_LIMIT, call).await.ok()?.ok()
}

/// A step that must work for the read to mean anything: if it doesn't, say
/// why on Ghostship's own log (the error text libvirt gave, nothing more).
async fn step<T, E: std::fmt::Display>(
    what: &str,
    call: impl Future<Output = Result<T, E>>,
) -> Option<T> {
    match tokio::time::timeout(CALL_LIMIT, call).await {
        Ok(Ok(done)) => Some(done),
        Ok(Err(error)) => {
            eprintln!("Listing virtual machines: libvirt's {what} failed: {error}");
            None
        }
        Err(_) => {
            eprintln!("Listing virtual machines: libvirt's {what} took more than 5 seconds");
            None
        }
    }
}

/// A read-only libvirt connection on the socket at `path`, signed in.
async fn open(path: &str) -> Option<GeneratedClient<Connection>> {
    let connection = step("connection", Connection::connect_unix(path)).await?;
    let rpc = GeneratedClient::new(connection);
    // libvirt's own sign-in step. A read-only socket either lets anyone in
    // ("none") or asks polkit, whose read-only "monitor" action everyone is
    // allowed by default and which takes no password. A sign-in that needs a
    // password (SASL) is never tried.
    let auth = step("sign-in step", rpc.auth_list()).await?;
    if !auth.types.contains(&AuthType::AuthNone) {
        if auth.types.contains(&AuthType::AuthPolkit) {
            step("sign-in through polkit", rpc.auth_polkit()).await?;
        } else {
            eprintln!(
                "Listing virtual machines: libvirt asks for a sign-in with a password, which Ghostship never uses"
            );
            return None;
        }
    }
    step(
        "open",
        rpc.connect_open(ConnectOpenArgs {
            name: Some("qemu:///system".to_string()),
            flags: READ_ONLY,
        }),
    )
    .await?;
    Some(rpc)
}

async fn read_from(path: &str) -> Option<Vec<Vm>> {
    let rpc = open(path).await?;
    let listed = step(
        "list of machines",
        rpc.connect_list_all_domains(ConnectListAllDomainsArgs {
            need_results: 1,
            flags: 0,
        }),
    )
    .await?;
    let mut vms = Vec::new();
    for domain in listed.domains.into_iter().take(MAX_VMS) {
        if let Some(vm) = one(&rpc, domain).await {
            vms.push(vm);
        }
    }
    vms.sort_by(|a, b| a.name.cmp(&b.name));
    Some(vms)
}

/// One machine. `None` when libvirt can't tell its info (it went away
/// between the list and the question).
async fn one(rpc: &GeneratedClient<Connection>, domain: NonnullDomain) -> Option<Vm> {
    let info = within(rpc.domain_get_info(DomainGetInfoArgs {
        dom: domain.clone(),
    }))
    .await?;
    let state = VmState::from_libvirt(i32::from(info.state));
    let macs = match within(rpc.domain_get_xml_desc(DomainGetXmlDescArgs {
        dom: domain.clone(),
        flags: 0,
    }))
    .await
    {
        Some(described) => macs_of(&described.xml),
        None => Vec::new(),
    };
    checked(&Vm {
        name: domain.name,
        state,
        cpus: u32::from(info.nr_virt_cpu),
        // libvirt counts in KiB.
        memory_mib: info.max_mem / 1024,
        macs,
    })
}

/// The hardware addresses of a machine's network cards, from its XML
/// (`domain/devices/interface/mac@address`), in the order written. A
/// document that doesn't parse, or is too long, gives none.
pub fn macs_of(xml: &str) -> Vec<String> {
    if xml.len() > MAX_XML {
        return Vec::new();
    }
    let options = roxmltree::ParsingOptions {
        allow_dtd: false,
        ..roxmltree::ParsingOptions::default()
    };
    let Ok(document) = roxmltree::Document::parse_with_options(xml, options) else {
        return Vec::new();
    };
    let root = document.root_element();
    if root.tag_name().name() != "domain" {
        return Vec::new();
    }
    let mut found = Vec::new();
    for devices in root.children().filter(|node| node.has_tag_name("devices")) {
        for interface in devices
            .children()
            .filter(|node| node.has_tag_name("interface"))
        {
            for mac in interface.children().filter(|node| node.has_tag_name("mac")) {
                if let Some(text) = mac
                    .attribute("address")
                    .and_then(ghostship_proto::lldp::mac)
                    && !found.contains(&text)
                {
                    found.push(text);
                }
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    /// A shut-off machine's XML exactly as libvirt 11.3 gave it over the
    /// read-only socket (`virsh -r dumpxml`), with its two network cards.
    const XML: &str = include_str!("../fixtures/libvirt-domain-shut-off.xml");

    #[test]
    fn cards_hardware_addresses_come_from_the_xml_in_order_once_each() {
        assert_eq!(
            macs_of(XML),
            vec![
                "52:54:00:54:00:03".to_string(),
                "52:54:00:54:00:04".to_string()
            ]
        );
        // A card written twice, or in capitals, is one card, in lowercase.
        assert_eq!(
            macs_of(
                "<domain><devices><interface><mac address='52:54:00:AA:BB:CC'/></interface><interface><mac address='52:54:00:aa:bb:cc'/></interface></devices></domain>"
            ),
            vec!["52:54:00:aa:bb:cc".to_string()]
        );
    }

    #[test]
    fn the_hosts_disks_a_machine_uses_come_from_its_xml() {
        let xml = r#"<domain type='kvm'><name>nas</name><devices>
            <disk type='block' device='disk'><source dev='/dev/disk/by-id/ata-ONE'/><target dev='sda'/></disk>
            <disk type='file' device='disk'><source file='/var/lib/libvirt/images/a.qcow2'/></disk>
            <disk type='file' device='cdrom'><target dev='sdb'/></disk>
        </devices></domain>"#;
        assert_eq!(disks_of(xml).unwrap(), vec!["/dev/disk/by-id/ata-ONE"]);
        assert!(disks_of("<domain>").is_none());
        assert!(disks_of("<other/>").is_none());
    }

    #[test]
    fn a_machine_with_no_cards_or_a_broken_document_gives_none() {
        assert!(macs_of("<domain><devices/></domain>").is_empty());
        assert!(macs_of("not xml").is_empty());
        assert!(macs_of("<other><devices><interface><mac address='52:54:00:2a:83:6b'/></interface></devices></other>").is_empty());
        // A card whose address isn't one is left out.
        assert!(macs_of(
            "<domain><devices><interface><mac address='nonsense'/></interface></devices></domain>"
        )
        .is_empty());
    }

    #[test]
    fn the_disk_under_an_overlay_counts_too() {
        let xml = "<domain><devices><disk type='file'><source file='/images/top.qcow2'/>\
            <backingStore type='file'><source file='/images/middle.qcow2'/>\
            <backingStore type='block'><source dev='/dev/sdb'/></backingStore>\
            </backingStore></disk></devices></domain>";
        assert_eq!(disks_of(xml), Some(vec!["/dev/sdb".to_string()]));
    }

    #[test]
    fn a_document_type_declaration_is_refused() {
        let xml = "<!DOCTYPE domain [<!ENTITY a 'b'>]><domain><devices/></domain>";
        assert!(macs_of(xml).is_empty());
        assert!(macs_of(&format!("<domain>{}</domain>", " ".repeat(MAX_XML))).is_empty());
    }

    #[test]
    fn the_sockets_tried_are_the_hosts_choice_or_libvirts_own_two() {
        // Not set in the test environment: libvirt's own two, read only.
        if std::env::var("GHOSTSHIP_LIBVIRT_SOCKET").is_err() {
            assert_eq!(sockets().len(), 2);
            assert!(sockets().iter().all(|path| path.ends_with("-sock-ro")));
        }
    }

    #[test]
    fn no_socket_gives_no_answer_and_does_not_hang() {
        // SAFETY-free: only this process's own variable, read by `sockets`.
        // The read must come back quickly with nothing when the socket isn't there.
        let started = std::time::Instant::now();
        let none = {
            let path = "/nonexistent/ghostship-test/libvirt-sock-ro";
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async { read_from(path).await })
        };
        assert!(none.is_none());
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    /// Against a real libvirt on this machine, read only: run with
    /// `cargo test -p ghostship live_libvirt -- --ignored --nocapture` where
    /// the guests made by `s4-guests.sh up` exist and the socket is reachable.
    #[test]
    #[ignore = "needs a real libvirt with the S4 test guests"]
    fn live_libvirt_lists_the_test_guests_read_only() {
        let vms = read().expect("libvirt's read-only socket answers");
        for vm in &vms {
            println!("{vm:?}");
        }
        let find = |name: &str| vms.iter().find(|vm| vm.name == name).expect(name);
        let running = find("s4-running");
        assert_eq!(running.state, VmState::Running);
        assert_eq!((running.cpus, running.memory_mib), (1, 256));
        assert_eq!(running.macs, vec!["52:54:00:54:00:01".to_string()]);
        assert_eq!(find("s4-paused").state, VmState::Paused);
        let stopped = find("s4-stopped");
        assert_eq!(stopped.state, VmState::Stopped);
        assert_eq!((stopped.cpus, stopped.memory_mib), (2, 512));
        assert_eq!(stopped.macs.len(), 2);
    }

    /// The connection really is read only: libvirt itself refuses a change
    /// (setting a machine to start with the host), which would otherwise
    /// work. Run like the test above.
    #[test]
    #[ignore = "needs a real libvirt with the S4 test guests"]
    fn live_libvirt_refuses_every_change_on_the_connection_ghostship_opens() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let path = sockets()
                .into_iter()
                .find(|p| std::path::Path::new(p).exists());
            let rpc = open(&path.expect("a libvirt socket")).await.expect("opens");
            let listed = rpc
                .connect_list_all_domains(ConnectListAllDomainsArgs {
                    need_results: 1,
                    flags: 0,
                })
                .await
                .unwrap();
            let stopped = listed
                .domains
                .into_iter()
                .find(|domain| domain.name == "s4-stopped")
                .expect("s4-stopped");
            let refused = rpc
                .domain_set_autostart(libvirt_pure::DomainSetAutostartArgs {
                    dom: stopped,
                    autostart: 1,
                })
                .await
                .expect_err("a read-only connection must refuse a change");
            println!("refused: {refused}");
            assert!(refused.to_string().contains("read only"), "{refused}");
        });
        runtime.shutdown_timeout(Duration::from_secs(1));
    }

    /// The library's connection task never ends by itself (see the top of
    /// this file); each read's own runtime does end it. Many reads leave no
    /// connection behind.
    #[test]
    #[ignore = "needs a real libvirt with the S4 test guests"]
    fn live_libvirt_reads_leave_no_connections_open() {
        let open_files = || std::fs::read_dir("/proc/self/fd").unwrap().count();
        assert!(read().is_some());
        let before = open_files();
        for _ in 0..40 {
            assert!(read().is_some());
        }
        let after = open_files();
        println!("open files before {before}, after 40 reads {after}");
        assert!(after <= before + 1, "{before} -> {after}");
    }
}
