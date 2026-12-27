#![allow(clippy::unwrap_used)]
use super::*;
use crate::own_data::OwnData;
use serde_json::json;

fn inspect(value: Value) -> ContainerInspectResponse {
    serde_json::from_value(value).unwrap()
}

/// A container with an ordinary compose app's settings.
fn ordinary() -> Value {
    json!({
        "Config": {
            "Image": "example.com/app:1",
            "Cmd": ["serve"],
            "Env": ["A=1", "DB_PASSWORD=abc"],
            "Labels": {"com.docker.compose.project": "demo"},
            "Healthcheck": {"Test": ["CMD-SHELL", "true"]}
        },
        "HostConfig": {
            "Binds": ["appdata:/data:rw"],
            "Memory": 64, "Tmpfs": {"/run/x": ""}, "ExtraHosts": ["db:192.0.2.9"],
            "NetworkMode": "demo", "IpcMode": "private", "Runtime": "runc",
            "LogConfig": {"Type": "json-file", "Config": {"max-size": "10m"}},
            "RestartPolicy": {"Name": "unless-stopped"}
        },
        "Mounts": [{"Type": "volume", "Name": "appdata", "Destination": "/data", "RW": true}]
    })
}

struct Case {
    was: Value,
    will: Value,
    changed: Vec<String>,
    same_image: bool,
    powers: bool,
    console: bool,
    own: BTreeSet<String>,
    /// Ghostship's data folder on the machine.
    own_folders: Vec<String>,
    guarded: BTreeMap<String, String>,
    typed: Vec<(String, Option<String>)>,
    image_env: Vec<String>,
}

impl Case {
    fn new(was: Value, changed: &[&str]) -> Self {
        Self {
            will: was.clone(),
            was,
            changed: changed.iter().map(|c| (*c).to_string()).collect(),
            same_image: true,
            powers: false,
            console: false,
            own: BTreeSet::new(),
            own_folders: Vec::new(),
            guarded: BTreeMap::new(),
            typed: Vec::new(),
            image_env: Vec::new(),
        }
    }

    fn check(&self) -> Result<(), String> {
        let was = inspect(self.was.clone());
        let will = inspect(self.will.clone());
        let body = ContainerCreateBody {
            host_config: will.host_config.clone(),
            ..ContainerCreateBody::default()
        };
        let spec = ContainerSpec {
            env: self
                .typed
                .iter()
                .map(|(name, value)| ghostship_proto::create::EnvSetting {
                    name: name.clone(),
                    value: value.clone(),
                })
                .collect(),
            ..ContainerSpec::default()
        };
        let image = ImageSets {
            env: self.image_env.clone(),
            ..ImageSets::default()
        };
        let target = crate::containers::Target {
            id: "app".to_string(),
            name: "app".to_string(),
            images: Vec::new(),
            labels: std::collections::HashMap::new(),
        };
        let mut own = OwnData::default();
        own.volumes.extend(self.own.iter().cloned());
        own.folders.extend(self.own_folders.iter().cloned());
        check(&Judged {
            name: "app",
            was: &was,
            will: &will,
            body: &body,
            spec: &spec,
            changed: &self.changed,
            same_image: self.same_image,
            powers: self.powers,
            console: self.console,
            bind_roots: &["/srv".to_string()],
            walk: &|folder| folder.contains("link").then(|| "a link".to_string()),
            own: &own,
            borrowed: &BTreeSet::new(),
            image: &image,
            guarded: &self.guarded,
            hidden: &|name, value| crate::inspect::value_unseen(&target, "", name, value),
        })
    }
}

#[test]
fn an_ordinary_app_takes_a_new_image_and_a_label() {
    let mut case = Case::new(ordinary(), &["image"]);
    case.same_image = false;
    case.console = true;
    case.will["Config"]["Image"] = json!("example.com/app:2");
    assert_eq!(case.check(), Ok(()));
    assert!(holds(inspect(ordinary()).host_config.as_ref()).is_empty());
}

#[test]
fn the_owners_labels_stay_as_they_are() {
    for (name, value) in [
        ("ghostship.deny", Value::Null),
        ("ghostship.hide-env", Value::Null),
        ("io.containers.autoupdate", json!("registry")),
        ("dev.dozzle.update", json!("true")),
        ("PODMAN_SYSTEMD_UNIT", json!("x.service")),
    ] {
        let mut case = Case::new(ordinary(), &["labels"]);
        case.was["Config"]["Labels"]["ghostship.deny"] = json!("stop");
        case.was["Config"]["Labels"]["ghostship.hide-env"] = json!("A");
        case.will = case.was.clone();
        let labels = case.will["Config"]["Labels"].as_object_mut().unwrap();
        if value.is_null() {
            labels.remove(name);
        } else {
            labels.insert(name.to_string(), value);
        }
        let why = case.check().unwrap_err();
        assert!(why.contains(name), "{why}");
    }
}

#[test]
fn ghostships_own_volume_is_never_kept() {
    let mut case = Case::new(ordinary(), &["restart_policy"]);
    case.own = BTreeSet::from(["appdata".to_string()]);
    case.powers = true;
    case.console = true;
    assert!(case.check().unwrap_err().contains("Ghostship"));
}

#[test]
fn a_protected_containers_volume_holds_all_but_a_few_settings() {
    let guarded = BTreeMap::from([("appdata".to_string(), "caddy".to_string())]);
    let mut case = Case::new(ordinary(), &["memory", "restart_policy", "labels"]);
    case.guarded = guarded.clone();
    case.will["HostConfig"]["Memory"] = json!(128);
    case.will["HostConfig"]["RestartPolicy"] = json!({"Name": "always"});
    case.will["Config"]["Labels"]["mine"] = json!("yes");
    assert_eq!(case.check(), Ok(()));
    // The image alone, with no folder in the form.
    case.same_image = false;
    assert!(case.check().unwrap_err().contains("caddy"));
    case.same_image = true;
    case.will["HostConfig"]["Binds"] = json!(["appdata:/elsewhere:rw"]);
    assert!(case.check().is_err());
    // Removing the volume is not held.
    case.will["HostConfig"]["Binds"] = json!([]);
    case.will["Mounts"] = json!([]);
    case.same_image = false;
    case.console = true;
    assert_eq!(case.check(), Ok(()));
}

#[test]
fn a_hold_on_the_host_goes_to_nothing_new() {
    let mut was = ordinary();
    was["HostConfig"]["Devices"] =
        json!([{"PathOnHost": "/dev/dri", "PathInContainer": "/dev/dri"}]);
    let mut case = Case::new(was, &["restart_policy"]);
    case.console = true;
    case.will["HostConfig"]["RestartPolicy"] = json!({"Name": "always"});
    assert_eq!(case.check(), Ok(()));
    case.same_image = false;
    assert!(case.check().unwrap_err().contains("devices"));
    case.powers = true;
    assert_eq!(case.check(), Ok(()));
}

#[test]
fn what_is_not_known_to_be_harmless_is_a_hold() {
    for (key, value) in [
        ("NetworkMode", json!("container:caddy")),
        ("NetworkMode", json!("host")),
        ("NetworkMode", json!("slirp4netns:allow_host_loopback=true")),
        ("SecurityOpt", json!(["seccomp=unconfined"])),
        ("SecurityOpt", json!(["label=type:spc_t"])),
        ("MaskedPaths", json!([])),
        ("GroupAdd", json!(["disk"])),
        ("Sysctls", json!({"net.ipv4.ip_forward": "1"})),
        ("CgroupParent", json!("/elsewhere")),
        ("Runtime", json!("something")),
        (
            "LogConfig",
            json!({"Type": "k8s-file", "Config": {"path": "/x"}}),
        ),
        ("UsernsMode", json!("ns:/proc/1/ns/user")),
        ("Annotations", json!({"io.podman.annotations.seccomp": "x"})),
        ("VolumesFrom", json!(["other"])),
    ] {
        let mut case = Case::new(ordinary(), &["privileged"]);
        case.console = true;
        case.will["HostConfig"][key] = value;
        assert!(case.check().is_err(), "{key}");
    }
}

#[test]
fn hidden_values_stay_with_what_they_were_given_to() {
    let mut case = Case::new(ordinary(), &["env"]);
    case.will["Config"]["Env"] = json!(["A=1", "DB_PASSWORD=abc", "DB_HOST=198.51.100.1"]);
    let why = case.check().unwrap_err();
    assert!(
        why.contains("variables") && !why.contains("198.51") && !why.contains("abc"),
        "{why}"
    );
    // Typed again, it is the asker's own.
    case.typed = vec![("DB_PASSWORD".to_string(), Some("abc".to_string()))];
    assert_eq!(case.check(), Ok(()));
    case.typed.clear();
    case.console = true;
    assert_eq!(case.check(), Ok(()));
}

#[test]
fn a_hidden_value_in_the_program_or_the_health_check_counts_too() {
    for (key, value) in [
        ("Cmd", json!(["serve", "--password=abc"])),
        (
            "Healthcheck",
            json!({"Test": ["CMD-SHELL", "PASSWORD=abc check"]}),
        ),
    ] {
        let mut was = ordinary();
        was["Config"]["Env"] = json!(["A=1"]);
        was["Config"][key] = value;
        let mut case = Case::new(was, &["env"]);
        case.will["Config"]["Env"] = json!(["A=1", "B=2"]);
        assert!(case.check().is_err(), "{key}");
    }
}

#[test]
fn the_machines_folders_need_powers_outside_the_roots() {
    let mut case = Case::new(ordinary(), &["binds"]);
    case.console = true;
    case.will["HostConfig"]["Binds"] = json!(["/etc:/data"]);
    assert!(case.check().unwrap_err().contains("/etc"));
    case.will["HostConfig"]["Binds"] = json!(["/srv/link:/data"]);
    assert!(case.check().unwrap_err().contains("a link"));
    case.will["HostConfig"]["Binds"] = json!(["/srv/media:/data"]);
    assert_eq!(case.check(), Ok(()));
}

#[test]
fn a_folder_it_has_stays_for_a_label() {
    let mut was = ordinary();
    was["HostConfig"]["Binds"] = json!(["/opt/media:/data"]);
    was["Mounts"] = json!([{"Type": "bind", "Source": "/opt/media", "Destination": "/data"}]);
    let mut case = Case::new(was, &["labels"]);
    case.console = true;
    case.will["Config"]["Labels"]["mine"] = json!("yes");
    assert_eq!(case.check(), Ok(()));
    case.same_image = false;
    assert!(case.check().unwrap_err().contains("/opt/media"));
}

#[test]
fn podmans_own_view_may_not_get_looser() {
    let old = json!({
        "AppArmorProfile": "a", "ProcessLabel": "u:r:container_t:s0:c1",
        "EffectiveCaps": ["CAP_CHOWN"], "BoundingCaps": ["CAP_CHOWN"],
        "Config": {"User": "1000", "Labels": {"ghostship.protected": "true"}},
        "HostConfig": {"ReadonlyRootfs": true, "SecurityOpt": ["no-new-privileges"],
            "PidMode": "private", "NetworkMode": "bridge"},
        "Mounts": [{"Destination": "/etc/h", "RW": false}]
    });
    assert_eq!(still_restricted(&old, &old, &[], None), Ok(None));
    for (path, value, words) in [
        ("/ProcessLabel", json!("u:r:spc_t:s0"), "SELinux"),
        (
            "/EffectiveCaps",
            json!(["CAP_CHOWN", "CAP_SYS_ADMIN"]),
            "capabilities",
        ),
        (
            "/HostConfig/ReadonlyRootfs",
            json!(false),
            "read-only file system",
        ),
        ("/HostConfig/SecurityOpt", json!([]), "security options"),
        (
            "/Mounts",
            json!([{"Destination": "/etc/h", "RW": true}]),
            "read-only folder",
        ),
        ("/Config/User", json!(""), "user"),
        ("/Config/Labels", json!({}), "labels"),
    ] {
        let mut new = old.clone();
        *new.pointer_mut(path).unwrap() = value;
        let why = still_restricted(&old, &new, &[], None).unwrap_err();
        assert!(why.contains(words), "{why}");
    }
}

#[test]
fn what_each_engine_sets_by_itself_is_not_a_hold() {
    // As Docker 29 and Podman 5.7 report an ordinary compose app.
    for host in [
        json!({"Runtime": "runc", "IpcMode": "private", "CgroupnsMode": "private",
            "NetworkMode": "fxnet", "ConsoleSize": [0, 0], "ShmSize": 67108864,
            "LogConfig": {"Type": "json-file", "Config": {"max-size": "10m"}},
            "MaskedPaths": ["/proc/acpi", "/proc/kcore", "/sys/firmware"],
            "ReadonlyPaths": ["/proc/bus", "/proc/sys"], "Tmpfs": {"/run/x": ""}}),
        json!({"Runtime": "oci", "IpcMode": "shareable", "CgroupnsMode": "private",
            "PidMode": "private", "UTSMode": "private", "NetworkMode": "bridge",
            "CgroupParent": "user.slice", "PidsLimit": 2048, "MemorySwappiness": -1,
            "LogConfig": {"Type": "journald", "Config": null},
            "Ulimits": [{"Name": "RLIMIT_NOFILE", "Soft": 524288, "Hard": 524288}],
            "Annotations": {"io.container.manager": "libpod",
                "org.opencontainers.image.stopSignal": "15",
                "org.systemd.property.TimeoutStopUSec": "uint64 20000000"}}),
    ] {
        let mut was = ordinary();
        was["HostConfig"] = host;
        assert!(holds(inspect(was).host_config.as_ref()).is_empty());
    }
}

#[test]
fn a_password_in_an_address_is_a_hidden_value() {
    let mut was = ordinary();
    was["Config"]["Env"] = json!(["DB=postgres://u:secretword@db.example/x"]);
    let mut case = Case::new(was, &["image"]);
    case.same_image = false;
    case.will["Config"]["Image"] = json!("example.com/other:1");
    let why = case.check().unwrap_err();
    assert!(!why.contains("secretword"), "{why}");
}

#[test]
fn networks_and_taken_variables_count_while_a_value_is_hidden() {
    let mut case = Case::new(ordinary(), &["networks"]);
    case.will["HostConfig"]["NetworkMode"] = json!("elsewhere");
    assert!(case.check().unwrap_err().contains("networks"));
    let mut case = Case::new(ordinary(), &["env"]);
    case.will["Config"]["Env"] = json!(["DB_PASSWORD=abc"]);
    assert!(case.check().unwrap_err().contains("variables"));
}

#[test]
fn a_container_with_a_hold_is_not_given_new_ports() {
    let mut was = ordinary();
    was["HostConfig"]["Devices"] =
        json!([{"PathOnHost": "/dev/dri", "PathInContainer": "/dev/dri"}]);
    let mut case = Case::new(was, &["ports"]);
    case.console = true;
    case.will["HostConfig"]["PortBindings"] = json!({"80/tcp": [{"HostPort": "8080"}]});
    assert!(case.check().unwrap_err().contains("ports"));
}

#[test]
fn what_the_image_sets_cannot_be_taken_away() {
    let mut case = Case::new(ordinary(), &["env"]);
    case.console = true;
    case.image_env = vec!["A=1".to_string()];
    case.will["Config"]["Env"] = json!(["DB_PASSWORD=abc"]);
    assert!(case.check().unwrap_err().contains("comes from the image"));
}

#[test]
fn a_tmpfs_cannot_vanish_while_folders_change() {
    let old = json!({"Mounts": [{"Type": "bind", "Destination": "/a"}],
        "HostConfig": {"Tmpfs": {"/run/x": ""}}});
    let new = json!({"Mounts": [], "HostConfig": {}});
    let why = still_restricted(&old, &new, &["binds".to_string()], None).unwrap_err();
    assert!(why.contains("/run/x"), "{why}");
    let new = json!({"Mounts": [], "HostConfig": {"Tmpfs": {"/run/x": ""}}});
    assert_eq!(
        still_restricted(&old, &new, &["binds".to_string()], None),
        Ok(None)
    );
}

#[test]
fn a_newer_image_may_say_other_things_of_itself() {
    let inspect = |image: &str, label: &str| json!({"Image": image, "Config": {"Labels": {"dev.dozzle.update": label}}});
    // Its own label changed with it: a line for the log, no refusal.
    let note = still_restricted(&inspect("a", "1"), &inspect("b", "2"), &[], None);
    assert!(note.unwrap().is_some());
    // One somebody set must still be there.
    let set = [("dev.dozzle.update".to_string(), "1".to_string())].into();
    let why = still_restricted(&inspect("a", "1"), &inspect("b", "2"), &[], Some(&set));
    assert!(why.unwrap_err().contains("labels"));
    // Under the same image nothing may differ.
    let why = still_restricted(&inspect("a", "1"), &inspect("a", "2"), &[], None);
    assert!(why.unwrap_err().contains("labels"));
    // Podman's own profile is named after its version.
    let under = |name: &str| json!({"AppArmorProfile": name});
    let old = under("containers-default-0.57.4");
    let new = under("containers-default-0.62.2");
    assert_eq!(still_restricted(&old, &new, &[], None), Ok(None));
    assert!(still_restricted(&old, &under(""), &[], None).is_err());
}

#[test]
fn a_right_guess_of_a_hidden_value_is_answered_like_a_wrong_one() {
    let answer = |typed: &str, will: &str| {
        let mut was = ordinary();
        was["HostConfig"]["Devices"] =
            json!([{"PathOnHost": "/dev/dri", "PathInContainer": "/dev/dri"}]);
        let mut case = Case::new(was, &["env"]);
        case.console = true;
        case.will["HostConfig"] = case.was["HostConfig"].clone();
        case.will["Config"]["Env"] = json!(["A=1", will]);
        case.typed = vec![("DB_PASSWORD".to_string(), Some(typed.to_string()))];
        case.check()
    };
    let right = answer("abc", "DB_PASSWORD=abc");
    assert!(right.is_err());
    assert_eq!(right, answer("zzz", "DB_PASSWORD=zzz"));
}

#[test]
fn what_differs_counts_without_having_been_sent() {
    // The image's name means another image now, and only a variable it
    // fills in differs.
    let mut case = Case::new(ordinary(), &[]);
    case.will["Config"]["Env"] = json!(["A=2", "DB_PASSWORD=abc"]);
    assert!(case.check().unwrap_err().contains("variables"));
}

#[test]
fn a_value_of_several_lines_does_not_hold_a_change() {
    // Shown, only not on one line: nothing of it is unseen.
    let mut was = ordinary();
    was["Config"]["Env"] = json!(["A=1", "NOTE=one\ntwo"]);
    let mut case = Case::new(was, &["env"]);
    case.will["Config"]["Env"] = json!(["A=2", "NOTE=one\ntwo"]);
    case.typed = vec![("A".to_string(), Some("2".to_string()))];
    case.check().unwrap();
}

#[test]
fn a_long_value_the_image_itself_sets_does_not_hold_a_change() {
    let long = format!("PATHS={}", "a".repeat(400));
    let mut was = ordinary();
    was["Config"]["Env"] = json!(["A=1", long]);
    let mut case = Case::new(was, &["env"]);
    case.will["Config"]["Env"] = json!(["A=2", long]);
    case.typed = vec![("A".to_string(), Some("2".to_string()))];
    assert!(case.check().unwrap_err().contains("variables"));
    case.image_env = vec![long];
    case.check().unwrap();
}

#[test]
fn an_id_in_the_labels_does_not_hold_a_change() {
    let id = "0123456789abcdef".repeat(4);
    let mut was = ordinary();
    for name in [
        "io.bottleship.replaces",
        "com.docker.compose.config-hash",
        "com.docker.compose.image",
    ] {
        was["Config"]["Labels"][name] = json!(id);
    }
    was["Config"]["Env"] = json!(["A=1"]);
    let mut case = Case::new(was, &["env"]);
    case.will["Config"]["Env"] = json!(["A=2"]);
    case.typed = vec![("A".to_string(), Some("2".to_string()))];
    case.check().unwrap();
    // Any other name with such a value is still counted, where labels count.
    case.changed = vec!["image".to_string()];
    case.same_image = false;
    case.will["Config"]["Env"] = case.was["Config"]["Env"].clone();
    case.typed.clear();
    case.check().unwrap();
    case.was["Config"]["Labels"]["other"] = json!(id);
    case.will["Config"]["Labels"]["other"] = json!(id);
    assert!(case.check().unwrap_err().contains("other"));
}

#[test]
fn podmans_note_of_the_process_limit_is_no_hold() {
    let mut was = ordinary();
    was["HostConfig"]["Annotations"] =
        json!({"io.podman.annotations.pids-limit": "2048", "io.container.manager": "libpod"});
    let mut case = Case::new(was, &["env"]);
    case.console = true;
    case.will["Config"]["Env"] = json!(["A=2", "DB_PASSWORD=abc"]);
    case.typed = vec![("A".to_string(), Some("2".to_string()))];
    case.check().unwrap();
}

/// The ordinary app with a value of the person's choosing sent as typed.
fn typed(changed: &[&str], name: &str, value: &str) -> Case {
    let mut case = Case::new(ordinary(), changed);
    case.typed.push((name.to_string(), Some(value.to_string())));
    case
}

#[test]
fn a_value_sent_for_a_setting_not_named_as_changed_is_not_typed() {
    // The variables aren't laid on, so the container's own would be kept for
    // the new image, whatever the request says it sent.
    let mut case = typed(&["image"], "DB_PASSWORD", "x");
    case.same_image = false;
    case.will["Config"]["Image"] = json!("example.com/other:1");
    let why = case.check().unwrap_err();
    assert!(why.contains("DB_PASSWORD"), "{why}");
    // Named, but not what the container will have.
    let mut case = typed(&["env", "image"], "DB_PASSWORD", "x");
    case.same_image = false;
    assert!(case.check().is_err());
}

#[test]
fn a_hidden_label_holds_its_family_and_the_program_but_no_variable() {
    let mut was = ordinary();
    was["Config"]["Env"] = json!(["A=1"]);
    was["Config"]["Labels"] = json!({
        "homepage.widget.key": "abc",
        "homepage.widget.url": "http://app",
        "other": "1"
    });
    let labels = |case: &mut Case, name: &str, value: &str| {
        case.will["Config"]["Labels"][name] = json!(value);
    };
    let mut case = Case::new(was.clone(), &["labels"]);
    labels(&mut case, "homepage.widget.url", "http://elsewhere");
    let why = case.check().unwrap_err();
    assert!(why.contains("homepage.widget.key"), "{why}");
    assert!(!why.contains("abc"), "{why}");
    // Another program's label is free.
    let mut case = Case::new(was.clone(), &["labels"]);
    labels(&mut case, "other", "2");
    assert_eq!(case.check(), Ok(()));
    // A container can't read its labels: variables don't count them.
    let mut case = Case::new(was.clone(), &["env"]);
    case.will["Config"]["Env"] = json!(["A=2"]);
    assert_eq!(case.check(), Ok(()));
    // The image does.
    let mut case = Case::new(was, &["image"]);
    case.same_image = false;
    assert!(case.check().unwrap_err().contains("homepage.widget.key"));
}

#[test]
fn a_few_plain_variables_ask_for_nothing_to_be_typed_again() {
    let with = |name: &str, value: &str| {
        let mut case = typed(&["env"], name, value);
        case.will["Config"]["Env"] = json!(["A=1", "DB_PASSWORD=abc", format!("{name}={value}")]);
        case.check()
    };
    for (name, value) in [
        ("TZ", "Europe/Riga"),
        ("PUID", "1000"),
        ("PGID", "1000"),
        ("UMASK", "022"),
        ("LANG", "en_US.UTF-8"),
        ("LC_ALL", "C"),
    ] {
        assert_eq!(with(name, value), Ok(()), "{name}");
    }
    for (name, value) in [
        ("TZ", "/etc/passwd"),
        ("TZ", "../x"),
        ("PUID", "root"),
        ("LANG", "a b"),
        ("LANG", "x/y"),
        ("DEBUG", "1"),
        ("tz", "UTC"),
    ] {
        let why = with(name, value).unwrap_err();
        assert!(why.contains("Type these again: DB_PASSWORD"), "{why}");
    }
}

#[test]
fn a_password_that_begins_with_a_dollar_is_still_one() {
    for words in [
        json!(["app", "--password", "$ecret1"]),
        json!(["CMD-SHELL", "app --password='$ecret1'"]),
        json!(["app", "--url", "redis://:$ecret@x@cache"]),
    ] {
        let mut was = ordinary();
        was["Config"]["Env"] = json!(["A=1"]);
        was["Config"]["Cmd"] = words.clone();
        let mut case = Case::new(was, &["env"]);
        case.will["Config"]["Env"] = json!(["A=1", "LD_PRELOAD=/x.so"]);
        let why = case.check().unwrap_err();
        assert!(why.contains("command"), "{words}: {why}");
        assert!(!why.contains("ecret"), "{why}");
    }
}

#[test]
fn composes_own_labels_hold_nothing_and_a_family_is_one_programs() {
    let long = "x:service_started:true,".repeat(20);
    let mut was = ordinary();
    was["Config"]["Env"] = json!(["A=1"]);
    was["Config"]["Labels"] = json!({
        "com.docker.compose.depends_on": long,
        "com.example.api-key": "abc",
        "com.example.url": "http://app",
        "com.other.enable": "true"
    });
    let change = |name: &str| {
        let mut case = Case::new(was.clone(), &["labels"]);
        case.will["Config"]["Labels"][name] = json!("new");
        case.check()
    };
    assert_eq!(change("com.other.enable"), Ok(()));
    assert!(
        change("com.example.url")
            .unwrap_err()
            .contains("com.example.api-key")
    );
    // Compose's label alone holds no image either.
    was["Config"]["Labels"]
        .as_object_mut()
        .unwrap()
        .remove("com.example.api-key");
    let mut case = Case::new(was, &["image"]);
    case.same_image = false;
    assert_eq!(case.check(), Ok(()));
}

#[test]
fn a_name_of_a_value_is_no_hidden_value() {
    let variables = [
        "DB",
        "DB_PASSWORD",
        "HOST",
        "KEY",
        "PASS",
        "REDIS_PASSWORD",
        "TOKEN",
    ]
    .into_iter()
    .collect();
    for words in [
        &["CMD-SHELL", "mysqladmin ping --password=$DB_PASSWORD"][..],
        &["CMD-SHELL", "mysqladmin ping -p\"${DB_PASSWORD}\""],
        &["CMD", "redis-cli", "-a", "$REDIS_PASSWORD", "ping"],
        &[
            "app",
            "--api-key=$KEY",
            "--url",
            "redis://:$PASS@cache:6379",
        ],
        &[
            "CMD-SHELL",
            "curl -H \"Authorization: Bearer $TOKEN\" localhost",
        ],
    ] {
        let words: Vec<String> = words.iter().map(|word| (*word).to_string()).collect();
        assert!(!hides(&words, &variables), "{words:?}");
    }
    for words in [
        &["app", "--api-key=abc"][..],
        &["app", "--api-key=abc$KEY"],
        &["CMD-SHELL", "ping --password=S3cret $HOST"],
        &["app", "--password", "S3cret", "$HOST"],
        &["app", "--url", "redis://:S3cret@cache:6379/$DB"],
    ] {
        let words: Vec<String> = words.iter().map(|word| (*word).to_string()).collect();
        assert!(hides(&words, &variables), "{words:?}");
    }
}

#[test]
fn a_health_check_that_names_a_variable_holds_nothing() {
    let mut was = ordinary();
    was["Config"]["Env"] = json!(["A=1"]);
    // `A` is one of its variables.
    was["Config"]["Healthcheck"] = json!({"Test": ["CMD-SHELL", "mysqladmin ping --password=$A"]});
    let mut case = Case::new(was.clone(), &["env"]);
    case.will["Config"]["Env"] = json!(["A=2"]);
    assert_eq!(case.check(), Ok(()));
    // A password written into it does hold them.
    was["Config"]["Healthcheck"] = json!({"Test": ["CMD-SHELL", "ping --password=abc"]});
    let mut case = Case::new(was, &["env"]);
    case.will["Config"]["Env"] = json!(["A=2"]);
    assert!(case.check().unwrap_err().contains("health check"));
}

#[test]
fn ghostships_data_folder_is_given_to_no_edit() {
    // The folder itself, also with `stack_powers` and with nothing changed.
    for powers in [false, true] {
        let mut case = Case::new(ordinary(), &["labels"]);
        case.own_folders = vec!["/srv/ghost".to_string()];
        case.powers = powers;
        case.will["HostConfig"]["Binds"] = json!(["/srv/ghost:/g"]);
        case.was = case.will.clone();
        let why = case.check().unwrap_err();
        assert!(why.contains("own data folder"), "{why}");
    }
}

/// As cAdvisor runs: the whole machine, read only.
#[test]
fn a_folder_above_the_data_that_it_has_holds_no_edit_back() {
    let mut was = ordinary();
    was["HostConfig"]["Binds"] = json!(["/:/rootfs:ro"]);
    was["Mounts"] = json!([{"Type": "bind", "Source": "/", "Destination": "/rootfs", "RW": false}]);
    let mut case = Case::new(was, &["restart_policy"]);
    case.own_folders = vec!["/srv/ghost".to_string()];
    case.will["HostConfig"]["RestartPolicy"] = json!({"Name": "always"});
    assert_eq!(case.check(), Ok(()));
    // Running another image, it reaches further.
    case.changed.push("image".to_string());
    case.same_image = false;
    case.will["Config"]["Image"] = json!("example.com/app:2");
    let why = case.check().unwrap_err();
    assert!(why.contains("holds Ghostship's own data folder"), "{why}");
}

#[test]
fn an_edit_adds_no_folder_above_the_data_without_stack_powers() {
    let mut case = Case::new(ordinary(), &["restart_policy", "binds"]);
    case.console = true;
    case.own_folders = vec!["/srv/ghost".to_string()];
    case.will["HostConfig"]["RestartPolicy"] = json!({"Name": "always"});
    case.will["HostConfig"]["Binds"] = json!(["appdata:/data:rw", "/:/rootfs:ro"]);
    let why = case.check().unwrap_err();
    assert!(why.contains("holds Ghostship's own data folder"), "{why}");
    case.powers = true;
    assert_eq!(case.check(), Ok(()));
}
