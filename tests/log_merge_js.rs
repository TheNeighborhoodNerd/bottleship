//! The merge of older log pages (static/machine-logs.js) has its own Node tests in tests/js.
//! They run here when `node` is on the machine; without it this says so and passes.

use std::process::Command;

#[test]
fn the_older_pages_merge_passes_its_node_tests() {
    let root = env!("CARGO_MANIFEST_DIR");
    let output = match Command::new("node")
        .args(["--test", "tests/js/log_merge.test.mjs"])
        .current_dir(root)
        .output()
    {
        Ok(output) => output,
        Err(_) => {
            eprintln!("node is not installed here: its tests were not run");
            return;
        }
    };
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
