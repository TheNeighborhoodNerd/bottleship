use super::*;

#[test]
fn stack_names_from_projects() {
    assert_eq!(stack_name_for("Paperless NGX"), "paperless-ngx");
    assert_eq!(stack_name_for("media_stack"), "media_stack");
    assert_eq!(stack_name_for("!!!"), "converted");
}
