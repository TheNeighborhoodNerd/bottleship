#![allow(clippy::unwrap_used, clippy::panic)]

use super::*;

#[test]
fn a_template_stack_goes_in_the_engines_own_folder() {
    let quadlet = place_for(StackKind::Quadlet, "films");
    assert_eq!(quadlet.role, FolderRole::Stacks);
    assert_eq!(quadlet.folder, 0);
    let compose = place_for(StackKind::Compose, "films");
    assert_eq!(compose.role, FolderRole::ComposeStacks);
}

#[test]
fn the_use_address_is_encoded() {
    let address = use_address("machine one", "paperless-ngx");
    assert_eq!(
        address,
        "/admin/templates/use?machine=machine%20one&template=paperless-ngx"
    );
}

#[test]
fn a_password_field_never_carries_a_value() {
    let field = Field {
        key: "secret".to_string(),
        label: "Secret".to_string(),
        help: None,
        kind: FieldKind::Password,
        default: None,
        required: true,
        options: Vec::new(),
    };
    let shown = field_input(&field, "typed-secret-9", &Limits::default()).into_string();
    assert!(!shown.contains("typed-secret-9"));
    assert!(shown.contains("autocomplete=\"new-password\""));
}

#[test]
fn folder_hints_name_the_machines_roots() {
    use crate::stacks::words::template_folder_hint;
    use ghostship_proto::stacks::powers::Limits;
    let roots = Limits::new(&[], &["/srv/media".to_string()]);
    assert!(template_folder_hint(&roots).contains("/srv/media"));
    // No roots and no stack_powers: no folder can be used, so it says how.
    assert!(template_folder_hint(&Limits::new(&[], &[])).contains("GHOSTSHIP_STACK_BIND_ROOTS"));
    let powers = Limits::new(&["stack_powers".to_string()], &[]);
    assert!(template_folder_hint(&powers).contains("full path"));
}
