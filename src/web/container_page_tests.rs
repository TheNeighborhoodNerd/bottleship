use super::*;

#[test]
fn update_is_off_while_the_host_is_not_connected() {
    let ui = Ui::default();
    let button = |action, connected| action_submit(&ui, action, "web", connected).into_string();
    let off = button(ContainerAction::Update, false);
    assert!(
        off.contains(" disabled") && off.contains("type=\"button\""),
        "{off}"
    );
    assert!(off.contains(words::STATE_OFFLINE), "{off}");
    let on = button(ContainerAction::Update, true);
    assert!(
        on.contains("type=\"submit\"") && !on.contains(" disabled"),
        "{on}"
    );
    assert!(!on.contains(words::STATE_OFFLINE), "{on}");
    // Only Update: the other actions are drawn as before.
    let other = button(ContainerAction::Restart, false);
    assert!(!other.contains(" disabled"), "{other}");
}
