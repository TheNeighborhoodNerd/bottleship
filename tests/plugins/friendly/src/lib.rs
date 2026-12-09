//! A well-behaved code plugin: writes each new member's name into the
//! `guestbook` collection, and draws the guestbook as page text.
use extism_pdk::*;
use serde_json::{Value, json};

#[host_fn]
extern "ExtismHost" {
    fn bottleship_read_rows(input: String) -> String;
    fn bottleship_add_row(input: String) -> String;
    fn bottleship_log(input: String);
}

#[plugin_fn]
pub fn on_event(input: String) -> FnResult<String> {
    let event: Value = serde_json::from_str(&input)?;
    let name = event["subject"].as_str().unwrap_or("someone");
    let answer = unsafe {
        bottleship_add_row(json!({ "collection": "guestbook", "values": { "name": name } }).to_string())?
    };
    let at = event["at"].as_i64().unwrap_or(0);
    unsafe { bottleship_log(format!("added {name} (event at {at}): {answer}"))? };
    Ok(answer)
}

#[plugin_fn]
pub fn draw_block(input: String) -> FnResult<String> {
    let asked: Value = serde_json::from_str(&input)?;
    let rows: Value = serde_json::from_str(&unsafe {
        bottleship_read_rows(json!({ "collection": "guestbook" }).to_string())?
    })?;
    let mut text = format!("## Guestbook ({})\n", asked["block"].as_str().unwrap_or(""));
    for row in rows["rows"].as_array().cloned().unwrap_or_default() {
        text.push_str(&format!("- {}\n", row["values"]["name"].as_str().unwrap_or("")));
    }
    Ok(text)
}
