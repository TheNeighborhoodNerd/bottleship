//! The Engine part of a machine's storage page (C5 Task 12, Portainer's
//! "Host"): what the engine is, how it runs, its counts and disk use.
//! Read only. Desktop first: three short fact groups side by side, then
//! the disk use, the full width.

use ghostship_proto::engine_info::EngineInfo;
use ghostship_proto::storage::DiskTotals;
use maud::{Markup, html};

use crate::machines::{Answer, words};

fn size(value: u64) -> String {
    words::size(i64::try_from(value).unwrap_or(i64::MAX))
}

fn fact(name: &str, value: &str) -> Markup {
    html! {
        @if !value.is_empty() {
            div.fact { dt { (name) } dd { (value) } }
        }
    }
}

/// The section, from the engine's answer (`None`: the Ghostship is too
/// old to give one) and the storage answer's totals.
pub fn section(info: Option<&Result<EngineInfo, Answer>>, totals: &DiskTotals) -> Markup {
    html! {
        @match info {
            None => p.notice { (words::ENGINE_UPDATE) },
            Some(Err(answer)) => p.notice.notice-important role="status" { (words::answer(answer).1) },
            Some(Ok(info)) => (facts(info)),
        }
        section.engine-disk aria-label=(words::ENGINE_DISK) {
            h2 { (words::ENGINE_DISK) }
            dl.fact-grid {
                (fact(words::STORAGE_TOTAL_IMAGES, &words::storage_total(totals.images, Some(totals.reclaimable_images))))
                (fact(words::STORAGE_TOTAL_VOLUMES, &words::storage_total(totals.volumes, Some(totals.reclaimable_volumes))))
                (fact(words::STORAGE_TOTAL_CONTAINERS, &size(totals.containers)))
                (fact(words::STORAGE_TOTAL_BUILD_CACHE, &size(totals.build_cache)))
            }
        }
    }
}

pub fn facts(info: &EngineInfo) -> Markup {
    let mode = if info.rootless {
        words::ENGINE_ROOTLESS
    } else {
        words::ENGINE_ROOTFUL
    };
    html! {
        div.engine-facts {
            section aria-label=(words::ENGINE_ABOUT) {
                h2 { (words::ENGINE_ABOUT) }
                dl.fact-list {
                    (fact(words::ENGINE_NAME, &info.engine))
                    (fact(words::ENGINE_VERSION, &info.version))
                    (fact(words::ENGINE_API, &info.api_version))
                    (fact(words::ENGINE_OS, &info.os))
                    (fact(words::ENGINE_KERNEL, &info.kernel))
                    (fact(words::ENGINE_ARCH, &info.arch))
                }
            }
            section aria-label=(words::ENGINE_RUNS) {
                h2 { (words::ENGINE_RUNS) }
                dl.fact-list {
                    (fact(words::ENGINE_MODE, mode))
                    (fact(words::ENGINE_STORAGE_DRIVER, &info.storage_driver))
                    (fact(words::ENGINE_LOGGING_DRIVER, &info.logging_driver))
                    (fact(words::ENGINE_CGROUPS, &words::engine_cgroups(&info.cgroup_version, &info.cgroup_driver)))
                    (fact(words::ENGINE_ROOT_DIR, &info.root_dir))
                    @if !info.security.is_empty() {
                        div.fact {
                            dt { (words::ENGINE_SECURITY) }
                            dd { ul.plain-list { @for option in &info.security { li { code { (option) } } } } }
                        }
                    }
                }
            }
            section aria-label=(words::ENGINE_COUNTS) {
                h2 { (words::ENGINE_COUNTS) }
                dl.fact-list {
                    (fact(words::ENGINE_CONTAINERS, &words::engine_container_counts(info.running, info.paused, info.stopped, info.containers)))
                    (fact(words::ENGINE_IMAGES, &info.images.to_string()))
                    (fact(words::ENGINE_CPUS, &info.cpus.to_string()))
                    (fact(words::ENGINE_MEMORY, &size(info.memory)))
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "../machine_engine_tests.rs"]
mod tests;
