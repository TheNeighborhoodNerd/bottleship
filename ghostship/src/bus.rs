//! The host's system bus, for the parts of the System tab its own services
//! answer (UDisks2, NetworkManager, AccountsService). Reading needs no
//! rights; every change is decided on the host by polkit.

use std::collections::HashMap;

use zbus::DBusError as _;
use zbus::{Connection, OwnedObjectPath, OwnedVariant};

/// An object's properties, by interface.
pub type Interfaces = HashMap<String, HashMap<String, OwnedVariant>>;
/// Everything a service has.
pub type Objects = HashMap<OwnedObjectPath, Interfaces>;

/// Connects to the system bus the host mounted.
pub async fn connect(address: &str) -> Result<Connection, String> {
    zbus::connection::Builder::address(address)
        .build()
        .await
        .map_err(|error| unreachable(&error.to_string()))
}

/// Why the bus couldn't be reached. AppArmor's refusal is passed on in the
/// bus's own words (#683): the mount and the account are there then, and
/// Bottleship knows the text.
fn unreachable(error: &str) -> String {
    if by_apparmor(error) {
        let said: String = error.chars().take(200).collect();
        return format!("Ghostship can't reach this machine's system bus: {said}");
    }
    "Ghostship can't reach this machine's system bus: mount /run/dbus/system_bus_socket, and with Docker give the machine an account for Ghostship (see the guide, \"The host itself\")"
        .to_string()
}

fn by_apparmor(error: &str) -> bool {
    error.contains("An AppArmor policy prevents")
}

/// How long the bus is given to answer while Ghostship says hello.
const HELLO_SECONDS: u64 = 3;

/// Whether AppArmor refuses Ghostship any of these buses. A bus that isn't
/// there, or doesn't answer, is not that.
pub async fn blocked_by_apparmor(addresses: &[&str]) -> bool {
    for address in addresses {
        let builder = zbus::connection::Builder::address(*address);
        let asked = tokio::time::timeout(
            std::time::Duration::from_secs(HELLO_SECONDS),
            builder.build(),
        )
        .await;
        if let Ok(Err(error)) = asked
            && by_apparmor(&error.to_string())
        {
            return true;
        }
    }
    false
}

/// What a service said, in words; `missing` when it isn't there at all.
pub fn said(error: &zbus::Error, service: &str, missing: &str) -> String {
    // A missing service or a refusal comes as the call's own error, or, from
    // the calls that go through the bus's standard interfaces, as the
    // standard error of the same name.
    let named = match error {
        zbus::Error::MethodError(name, detail, _) => Some((name.to_string(), detail.clone())),
        zbus::Error::FDO(standard) => Some((
            standard.name().to_string(),
            standard.description().map(str::to_string),
        )),
        _ => None,
    };
    if let Some((name, detail)) = named {
        if name.ends_with(".ServiceUnknown") || name.ends_with(".NameHasNoOwner") {
            return missing.to_string();
        }
        if name.ends_with(".NotAuthorized")
            || name.ends_with(".PermissionDenied")
            || name.ends_with(".AccessDenied")
            || name.ends_with(".AuthorizationFailed")
        {
            return format!(
                "this machine's own rules don't let Ghostship do that: add the polkit rule from the guide (\"The host itself\"). {service} said no."
            );
        }
        if let Some(detail) = detail {
            let detail: String = detail
                .chars()
                .filter(|c| !c.is_control())
                .take(200)
                .collect();
            return format!("{service} said: {detail}");
        }
    }
    let detail: String = error.to_string().chars().take(200).collect();
    format!("{service} said: {detail}")
}

/// An object or a part of it the service hasn't shown yet.
pub fn not_there_yet(error: &zbus::Error) -> bool {
    matches!(error, zbus::Error::MethodError(name, _, _)
        if [".UnknownMethod", ".UnknownInterface", ".UnknownObject"]
            .iter()
            .any(|end| name.as_str().ends_with(end)))
}

pub async fn proxy<'a>(
    bus: &'a Connection,
    service: &'a str,
    path: &'a str,
    interface: &'a str,
) -> zbus::Result<zbus::Proxy<'a>> {
    zbus::Proxy::new(bus, service, path, interface).await
}

/// Everything `service` has, from its object manager at `path`.
pub async fn objects(bus: &Connection, service: &str, path: &str) -> zbus::Result<Objects> {
    proxy(bus, service, path, "org.freedesktop.DBus.ObjectManager")
        .await?
        .call("GetManagedObjects", &())
        .await
}

/// All properties of one interface of one object.
pub async fn properties(
    bus: &Connection,
    service: &str,
    path: &str,
    interface: &str,
) -> zbus::Result<HashMap<String, OwnedVariant>> {
    proxy(bus, service, path, "org.freedesktop.DBus.Properties")
        .await?
        .call("GetAll", &(interface,))
        .await
}

/// A property as the type it should have, or nothing.
pub fn get<'a, T: TryFrom<&'a OwnedVariant>>(
    all: &'a HashMap<String, OwnedVariant>,
    name: &str,
) -> Option<T> {
    all.get(name).and_then(|value| T::try_from(value).ok())
}

pub fn text(all: &HashMap<String, OwnedVariant>, name: &str) -> String {
    get::<&str>(all, name).unwrap_or_default().to_string()
}

pub fn path(all: &HashMap<String, OwnedVariant>, name: &str) -> String {
    get::<&zbus::ObjectPath<'_>>(all, name)
        .map(|path| path.as_str().to_string())
        .unwrap_or_default()
}

/// A property that is a list, taken as a list of `T`.
pub fn list<T>(all: &HashMap<String, OwnedVariant>, name: &str) -> Vec<T>
where
    Vec<T>: TryFrom<OwnedVariant>,
{
    all.get(name)
        .and_then(|value| value.try_clone().ok())
        .and_then(|value| Vec::<T>::try_from(value).ok())
        .unwrap_or_default()
}

/// A path as udisks writes them: bytes with a zero at the end.
pub fn bytes_text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

/// Building what a service would say, for tests.
#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub mod made {
    use super::*;
    use zbus::Variant;

    pub fn all(list: Vec<(&str, Variant<'_>)>) -> HashMap<String, OwnedVariant> {
        list.into_iter()
            .map(|(name, value)| (name.to_string(), value.try_to_owned().unwrap()))
            .collect()
    }

    pub fn path(text: &str) -> Variant<'static> {
        Variant::ObjectPath(zbus::ObjectPath::try_from(text.to_string()).unwrap())
    }

    pub fn bytes(text: &str) -> Vec<u8> {
        let mut bytes = text.as_bytes().to_vec();
        bytes.push(0);
        bytes
    }

    pub fn object(
        objects: &mut Objects,
        at: &str,
        interfaces: Vec<(&str, HashMap<String, OwnedVariant>)>,
    ) {
        objects.insert(
            OwnedObjectPath::try_from(at.to_string()).unwrap(),
            interfaces
                .into_iter()
                .map(|(name, all)| (name.to_string(), all))
                .collect(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_apparmors_refusal_is_passed_on() {
        let refused = "org.freedesktop.DBus.Error.AccessDenied: An AppArmor policy prevents this sender from sending this message to this recipient";
        assert!(unreachable(refused).contains(refused));
        assert!(unreachable("No such file or directory").contains("mount /run/dbus"));
    }

    #[tokio::test]
    async fn a_bus_that_is_not_there_is_not_apparmor() {
        assert!(!blocked_by_apparmor(&["unix:path=/nowhere/at/all", "nonsense"]).await);
    }

    #[test]
    fn a_service_the_host_lacks_is_said_plainly_however_it_arrives() {
        let gone = zbus::Error::FDO(Box::new(zbus::fdo::Error::ServiceUnknown(
            "The name org.freedesktop.NetworkManager was not provided by any .service files"
                .to_string(),
        )));
        assert_eq!(
            said(&gone, "NetworkManager", "no NetworkManager"),
            "no NetworkManager"
        );
        let refused = zbus::Error::FDO(Box::new(zbus::fdo::Error::AccessDenied("no".to_string())));
        assert!(said(&refused, "NetworkManager", "").contains("polkit"));
    }
}
