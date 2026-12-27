//! Whether a container made again has what the old one had. An engine can
//! take a setting it is asked for and leave it out without a word (Podman
//! 5.4's Docker-style interface does with `--ulimit`), so the new container
//! is read back from Podman's own inspect before it starts
//! ([`crate::update`]'s swap), and what is missing is named.
//!
//! A refusal names settings, never a value.

use std::collections::{BTreeMap, BTreeSet};

use bollard::models::ContainerCreateBody;
use serde_json::Value;

use crate::unreported::{Unreported, capability, limit_name};

/// The limits every container has without anyone setting them: what an
/// engine gives by default may change, so these count only where somebody
/// set them.
const DEFAULT_LIMITS: [&str; 2] = ["nofile", "nproc"];

/// Whether a value says nothing.
fn unset(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Bool(set) => !set,
        Value::Number(number) => number.as_i64() == Some(0),
        Value::String(text) => text.is_empty(),
        Value::Array(list) => list.is_empty(),
        Value::Object(map) => map.values().all(unset),
    }
}

/// A list's items, whatever their order.
fn items(value: &Value) -> BTreeSet<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .map(|one| {
            one.as_str()
                .or_else(|| one["PathInContainer"].as_str())
                .map_or_else(|| one.to_string(), str::to_string)
        })
        .collect()
}

/// A table's entries, each with its options in order.
fn entries(value: &Value) -> BTreeMap<String, BTreeSet<String>> {
    value
        .as_object()
        .into_iter()
        .flatten()
        .map(|(key, options)| {
            let options = options.as_str().unwrap_or_default().split(',');
            (key.clone(), options.map(str::to_string).collect())
        })
        .collect()
}

/// The process limits of an inspect, by their plain name.
fn limits(inspect: &Value) -> BTreeMap<String, (i64, i64)> {
    inspect["HostConfig"]["Ulimits"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|limit| {
            Some((
                limit_name(limit["Name"].as_str()?),
                (limit["Soft"].as_i64()?, limit["Hard"].as_i64()?),
            ))
        })
        .collect()
}

/// The settings of the machine's side that are one value each, with the
/// form's field that changes them.
const SINGLE: [(&str, &str, &str); 14] = [
    ("Memory", "memory", "the memory limit"),
    ("MemorySwap", "memory", "the memory limit"),
    ("MemoryReservation", "memory", "the memory reservation"),
    ("NanoCpus", "cpus", "the CPU limit"),
    ("CpuPeriod", "cpus", "the CPU limit"),
    ("CpuQuota", "cpus", "the CPU limit"),
    ("CpuShares", "", "the CPU shares"),
    ("CpusetCpus", "", "the CPUs it runs on"),
    ("CpusetMems", "", "the memory nodes it uses"),
    ("BlkioWeight", "", "the disk weight"),
    ("ShmSize", "", "the shared memory size"),
    ("PidsLimit", "", "the process limit"),
    ("Init", "", "the init process"),
    (
        "OomKillDisable",
        "",
        "protection from running out of memory",
    ),
];

/// The old one's devices the new one must list before it has run. Podman puts
/// in what a card asked for by name brings only at the start, so with such a
/// card only those given by path can be looked for yet.
fn to_find(host: &Value, set: &Unreported) -> BTreeSet<String> {
    let all = items(&host["Devices"]);
    if !set.has_cards() {
        return all;
    }
    let paths: Vec<&str> = set
        .devices
        .iter()
        .filter(|device| !device.container.is_empty())
        .map(|device| device.container.trim_end_matches('/'))
        .collect();
    // A folder of devices is listed one by one.
    all.into_iter()
        .filter(|at| {
            paths.iter().any(|path| {
                at.strip_prefix(path)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            })
        })
        .collect()
}

/// Once the new one runs: every device the old one had.
pub fn devices_whole(old: &Value, running: &Value) -> Result<(), String> {
    let had = items(&old["HostConfig"]["Devices"]);
    if had.is_subset(&items(&running["HostConfig"]["Devices"])) {
        return Ok(());
    }
    Err(
        "made again, it doesn't have these as before: devices. Change it where it was made"
            .to_string(),
    )
}

/// `old` and `new` are Podman's own inspect of the two containers, `asked`
/// what the new one was to be made from, `changed` what a person asked to
/// change, `set` what somebody set on this container.
pub fn made_whole(
    old: &Value,
    new: &Value,
    asked: &ContainerCreateBody,
    changed: &[String],
    set: &Unreported,
) -> Result<(), String> {
    let edited = |field: &str| changed.iter().any(|c| c == field);
    let mut lost: BTreeSet<String> = BTreeSet::new();
    let mut gone = |what: &str| {
        lost.insert(what.to_string());
    };
    let (was, is) = (&old["HostConfig"], &new["HostConfig"]);

    let now = limits(new);
    for (name, limit) in limits(old) {
        let counts = set.ulimits.contains_key(&name) || !DEFAULT_LIMITS.contains(&name.as_str());
        if counts && now.get(&name) != Some(&limit) {
            gone(&format!("the {name} limit (--ulimit)"));
        }
    }
    for (key, field, what) in SINGLE {
        // The rate is the limit: how it is divided up follows from it.
        if matches!(key, "CpuPeriod" | "CpuQuota") && !unset(&was["NanoCpus"]) {
            continue;
        }
        if !edited(field) && !unset(&was[key]) && was[key] != is[key] {
            gone(what);
        }
    }
    // Set by somebody only when above nothing: an engine writes its own.
    let score = was["OomScoreAdj"].as_i64().unwrap_or(0);
    if score != 0 && is["OomScoreAdj"].as_i64() != Some(score) {
        gone("protection from running out of memory");
    }
    if !edited("restart_policy") {
        let policy = |host: &Value| {
            let policy = &host["RestartPolicy"];
            let name = policy["Name"].as_str().unwrap_or_default().to_string();
            let tries = policy["MaximumRetryCount"].as_i64().unwrap_or(0);
            (name, tries)
        };
        let had = policy(was);
        if !matches!(had.0.as_str(), "" | "no") && had != policy(is) {
            gone("the restart policy");
        }
    }
    let had = entries(&was["Tmpfs"]);
    let has = entries(&is["Tmpfs"]);
    if had.iter().any(|(at, options)| has.get(at) != Some(options)) {
        gone("a tmpfs folder");
    }
    for (key, what) in [
        ("ExtraHosts", "extra hosts"),
        ("Dns", "DNS servers"),
        ("DnsOptions", "DNS options"),
        ("DnsSearch", "DNS search names"),
        ("GroupAdd", "extra groups"),
    ] {
        if !items(&was[key]).is_subset(&items(&is[key])) {
            gone(what);
        }
    }
    // The form only ever adds devices: the old ones stay.
    if !edited("privileged") && !to_find(was, set).is_subset(&items(&is["Devices"])) {
        gone("devices");
    }
    // Those added by name: what an engine gives by default may change.
    if !edited("cap_add") && !edited("privileged") {
        let names = |value: &Value| -> BTreeSet<String> {
            items(value).iter().filter_map(|c| capability(c)).collect()
        };
        let mut added = names(&was["CapAdd"]);
        added.extend(set.cap_add.iter().cloned());
        let has = names(&new["BoundingCaps"]);
        if !added.is_subset(&has) && !added.contains("ALL") {
            gone("added capabilities");
        }
    }
    let log = |host: &Value, name: &str| {
        let value = host["LogConfig"][name].as_str().unwrap_or_default();
        // How Podman writes "no size".
        if value == "-1B" { "" } else { value }.to_string()
    };
    for name in ["Type", "Tag", "Size"] {
        let had = log(was, name);
        if !had.is_empty() && had != log(is, name) {
            gone("the log settings");
        }
    }

    let (config, made) = (&old["Config"], &new["Config"]);
    let env = items(&made["Env"]);
    for line in asked.env.iter().flatten() {
        if !env.contains(line) {
            let name: String = line.chars().take_while(|c| *c != '=').take(80).collect();
            gone(&format!("the variable {name}"));
        }
    }
    for (name, value) in asked.labels.iter().flatten() {
        if made["Labels"][name].as_str() != Some(value) {
            let name: String = name.chars().take(80).collect();
            gone(&format!("the label {name}"));
        }
    }
    if let Some(test) = asked
        .healthcheck
        .as_ref()
        .and_then(|check| check.test.as_ref())
        .filter(|test| !test.is_empty())
        && items(&made["Healthcheck"]["Test"]) != test.iter().cloned().collect()
    {
        gone("the health check");
    }
    for (key, set, what) in [
        ("StopSignal", asked.stop_signal.is_some(), "the stop signal"),
        ("StopTimeout", asked.stop_timeout.is_some(), "the stop time"),
        (
            "WorkingDir",
            asked.working_dir.is_some(),
            "the working folder",
        ),
        ("Tty", asked.tty == Some(true), "the terminal"),
        (
            "OpenStdin",
            asked.open_stdin == Some(true),
            "the open input",
        ),
    ] {
        if set && !unset(&config[key]) && config[key] != made[key] {
            gone(what);
        }
    }

    if lost.is_empty() {
        return Ok(());
    }
    let mut lost = lost.into_iter().collect::<Vec<_>>();
    lost.truncate(12);
    Err(format!(
        "made again, it wouldn't have these as before: {}. Change it where it was made",
        lost.join(", ")
    ))
}

#[cfg(test)]
#[path = "made_whole_tests.rs"]
mod tests;
