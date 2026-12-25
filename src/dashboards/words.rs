//! Words and small sentences the boards put together out of numbers. They
//! live here, not in the page code, so a page holds no quoted wording.

/// The option names the local items read.
pub const OPTION_RUNNING_ONLY: &str = "runningOnly";
/// An alerts item: what is wrong now, or the person's own alerts.
pub const OPTION_ALERTS_SHOW: &str = "show";
pub const ALERTS_SHOW_OWN: &str = "My alerts, as in the bell";
pub const OPTION_ALERTS_SOUND: &str = "sound";
pub const OPTION_SORT_BY: &str = "sortBy";
pub const OPTION_SHOW_UPTIME: &str = "showUptime";
pub const OPTION_SHOW_RESPONSE_TIME: &str = "showResponseTime";
pub const OPTION_SHOW_BARS: &str = "showBars";
pub const OPTION_FIRST_DAY_OF_WEEK: &str = "firstDayOfWeek";

/// What the activity log calls a graph saved on the Graphs page.
pub const QUERY_GRAPH: &str = "graph";

/// The same log's words for saving one, and what that did to dashboards.
pub fn query_graph_saved(name: &str, narrowed: usize) -> String {
    match narrowed {
        0 => name.to_string(),
        1 => format!("{name} (1 dashboard item set back to admins only)"),
        many => format!("{name} ({many} dashboard items set back to admins only)"),
    }
}

/// Parts of a line's second row are joined with this.
pub const JOIN: &str = " · ";

pub fn joined(parts: &[String]) -> String {
    parts.join(JOIN)
}

/// A drive's line: which machine, which drive.
pub fn drive_title(machine: &str, drive: &str) -> String {
    format!("{machine}{JOIN}{drive}")
}

/// How much of a drive is used.
pub fn used_of(used: &str, total: &str) -> String {
    format!("{used} / {total}")
}

/// A machine's second row: processor and memory.
pub fn processor_and_memory(cpu_label: &str, cpu: u64, memory_label: &str, memory: u64) -> String {
    format!("{cpu_label} {cpu}%{JOIN}{memory_label} {memory}%")
}

pub fn disk_part(label: &str, percent: u64) -> String {
    format!("{JOIN}{label} {percent}%")
}

pub fn heat(degrees: impl std::fmt::Display) -> String {
    format!("{degrees} °C")
}

pub fn heat_part(degrees: impl std::fmt::Display) -> String {
    format!("{JOIN}{}", heat(degrees))
}

/// A container's state with its health after it, unless it has none.
pub fn state_with_health(state: &str, health: &str) -> String {
    format!("{state} ({health})")
}

pub fn milliseconds(ms: i64) -> String {
    format!("{ms} ms")
}

/// What is wrong, and for how long.
pub fn detail_for(detail: &str, ago: &str) -> String {
    format!("{detail}{JOIN}{ago}")
}

/// Under the Hosts item's comparison chart.
pub const LAST_DAY: &str = "Last 24 hours";

/// A host in the comparison's key, with its reading now.
pub fn compared(name: &str, now: Option<u8>) -> String {
    now.map_or_else(
        || name.to_string(),
        |percent| format!("{name} {percent}% now"),
    )
}
