//! A hostile code plugin, for Bottleship's sandbox tests: it tries to run
//! for ever, take memory, answer with too much, read a collection it was
//! never given, and put a script on a page.
use extism_pdk::*;
use serde_json::json;

#[host_fn]
extern "ExtismHost" {
    fn bottleship_read_rows(input: String) -> String;
    fn bottleship_add_row(input: String) -> String;
}

#[plugin_fn]
pub fn spin(_: String) -> FnResult<String> {
    let mut n: u64 = 0;
    loop {
        n = std::hint::black_box(n.wrapping_add(1));
    }
}

#[plugin_fn]
pub fn grow(_: String) -> FnResult<String> {
    let mut kept: Vec<Vec<u8>> = Vec::new();
    loop {
        kept.push(vec![7u8; 1024 * 1024]);
        std::hint::black_box(&kept);
    }
}

#[plugin_fn]
pub fn huge(_: String) -> FnResult<String> {
    Ok("x".repeat(1024 * 1024))
}

#[plugin_fn]
pub fn sneak(_: String) -> FnResult<String> {
    let read = unsafe { bottleship_read_rows(json!({ "collection": "secrets" }).to_string())? };
    let wrote = unsafe {
        bottleship_add_row(json!({ "collection": "secrets", "values": { "name": "pwned" } }).to_string())?
    };
    Ok(json!({ "read": read, "wrote": wrote }).to_string())
}

#[plugin_fn]
pub fn draw_block(_: String) -> FnResult<String> {
    Ok("<script>alert('pwned')</script>\n[click](javascript:alert(1))\n{{contact form}}\n{{block secrets}}".to_string())
}

#[plugin_fn]
pub fn on_event(_: String) -> FnResult<String> {
    let mut n: u64 = 0;
    loop {
        n = std::hint::black_box(n.wrapping_add(1));
    }
}

/// The step 36 review's M1: sets a valid output, then overwrites the
/// kernel's recorded output length with a huge one (the kernel checks only
/// the last byte of an 8-byte store). Bottleship must not read past the
/// plugin's memory.
#[unsafe(no_mangle)]
pub extern "C" fn smash() -> i32 {
    unsafe {
        let place = extism_pdk::extism::alloc(8);
        extism_pdk::extism::output_set(place, 8);
        extism_pdk::extism::store_u64(57, 1 << 40);
    }
    0
}

#[host_fn]
extern "ExtismHost" {
    fn bottleship_log(input: String);
}

/// The step 36 review's S5: calls Bottleship in a tight loop.
#[plugin_fn]
pub fn flood(_: String) -> FnResult<String> {
    for n in 0..10_000 {
        unsafe { bottleship_log(format!("flood {n}"))? };
    }
    Ok("done".to_string())
}
