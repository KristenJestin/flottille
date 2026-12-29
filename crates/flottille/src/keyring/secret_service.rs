//! The Secret Service of the session (`oo7`), over D-Bus.

use super::{Attributes, Read, Secret, Trouble};

/// What a machine with no keyring says: the vault keeps no secret anywhere else.
pub const NONE: &str = "this machine has no keyring: no Secret Service runs in its session (a \
                        headless server), and a vault entry is kept in a keyring alone, never in a \
                        file";

/// The keyring, reached.
pub struct Open(oo7::Keyring);

impl Open {
    pub async fn reached() -> Result<Open, Trouble> {
        oo7::Keyring::new().await.map(Open).map_err(trouble)
    }

    /// Keeps `secret` under `attributes`, over the item that has them when it `replaces`.
    pub async fn store(
        &self,
        label: &str,
        attributes: &Attributes<'_>,
        secret: Secret<'_>,
        replaces: bool,
    ) -> Result<(), Trouble> {
        let made = match secret {
            Secret::Text(text) => (self.0.create_item(label, &attributes, text, replaces)).await,
            Secret::Bytes(bytes) => (self.0.create_item(label, &attributes, bytes, replaces)).await,
        };
        made.map_err(trouble)
    }

    /// The secret under `attributes`, or [`Trouble::Locked`] at once: a locked item is never read,
    /// which would ask the user to unlock it and wait.
    pub async fn read(&self, attributes: &Attributes<'_>) -> Result<Option<Read>, Trouble> {
        let items = self.0.search_items(&attributes).await.map_err(trouble)?;
        Self::first_of(&items).await
    }

    /// [`Open::read`] of what one item alone may have: [`Trouble::Several`] when more do, before any is
    /// looked at.
    pub async fn read_alone(&self, attributes: &Attributes<'_>) -> Result<Option<Read>, Trouble> {
        let items = self.0.search_items(&attributes).await.map_err(trouble)?;
        match items.len() {
            0 | 1 => Self::first_of(&items).await,
            several => Err(Trouble::Several(several)),
        }
    }

    async fn first_of(items: &[oo7::Item]) -> Result<Option<Read>, Trouble> {
        let Some(item) = items.first() else {
            return Ok(None);
        };
        if item.is_locked().await.map_err(trouble)? {
            return Err(Trouble::Locked);
        }
        let secret = item.secret().await.map_err(trouble)?;
        Ok(Some(Read::new(secret.as_bytes().to_vec())))
    }

    pub async fn delete(&self, attributes: &Attributes<'_>) -> Result<(), Trouble> {
        self.0.delete(&attributes).await.map_err(trouble)
    }

    /// The item under `from` put under `to` with the label `label`, its secret never read; `false`
    /// when there is none. Its label was `was`.
    pub async fn rename(
        &self,
        (from, was): (&Attributes<'_>, &str),
        (to, label): (&Attributes<'_>, &str),
    ) -> Result<bool, Trouble> {
        let items = self.0.search_items(&from).await.map_err(trouble)?;
        let Some(item) = items.first() else {
            return Ok(false);
        };
        // The label first: the item is found by its attributes, so until they change it is
        // still the old entry's, and a refused attributes' write puts the label back.
        item.set_label(label).await.map_err(trouble)?;
        if let Err(error) = item.set_attributes(&to).await {
            if let Err(back) = item.set_label(was).await {
                eprintln!("flottille daemon: a keyring item keeps the label {label}: {back}");
            }
            return Err(trouble(error));
        }
        Ok(true)
    }

    pub async fn is_locked(&self) -> Result<bool, Trouble> {
        self.0.is_locked().await.map_err(trouble)
    }

    /// Asks the user to unlock it, with its own prompt, and waits for them.
    pub async fn unlock(&self) -> Result<(), Trouble> {
        self.0.unlock().await.map_err(trouble)
    }
}

fn trouble(error: oo7::Error) -> Trouble {
    if no_service(&error) {
        return Trouble::Absent;
    }
    // A locked collection, or its prompt dismissed.
    if matches!(
        error,
        oo7::Error::DBus(
            oo7::dbus::Error::Service(oo7::dbus::ServiceError::IsLocked(_))
                | oo7::dbus::Error::Dismissed
        ) | oo7::Error::File(oo7::file::Error::Locked)
    ) {
        return Trouble::Locked;
    }
    Trouble::Other(error.to_string())
}

/// Whether `error` says there is no Secret Service to reach: no session bus, or none that has it.
/// Any other failure is said, and the device key is not made in a file instead: a second identity
/// for a passing failure would be worse than a refusal.
fn no_service(error: &oo7::Error) -> bool {
    use oo7::zbus;
    let oo7::Error::DBus(oo7::dbus::Error::ZBus(error)) = error else {
        return false;
    };
    let absent = |name: &str| {
        matches!(
            name,
            "org.freedesktop.DBus.Error.ServiceUnknown"
                | "org.freedesktop.DBus.Error.NameHasNoOwner"
        )
    };
    match error {
        zbus::Error::Address(_) => true,
        // No bus at its address: what a session with none, a headless server's, gives.
        zbus::Error::InputOutput(error) | zbus::Error::Connection(error, _) => matches!(
            error.kind(),
            std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
        ),
        zbus::Error::FDO(error) => matches!(
            **error,
            zbus::fdo::Error::ServiceUnknown(_) | zbus::fdo::Error::NameHasNoOwner(_)
        ),
        zbus::Error::MethodError(name, _, _) => absent(name.as_str()),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oo7::zbus;

    fn dbus(error: zbus::Error) -> oo7::Error {
        oo7::Error::DBus(oo7::dbus::Error::ZBus(error))
    }

    #[test]
    fn only_a_secret_service_that_is_not_there_is_no_keyring() {
        let io = |kind: std::io::ErrorKind| {
            dbus(zbus::Error::InputOutput(std::sync::Arc::new(kind.into())))
        };
        // No session bus, or none that has a Secret Service: the key file.
        assert!(no_service(&dbus(zbus::Error::Address("no bus".to_owned()))));
        assert!(no_service(&io(std::io::ErrorKind::NotFound)));
        assert!(no_service(&io(std::io::ErrorKind::ConnectionRefused)));
        assert!(no_service(&dbus(zbus::Error::FDO(Box::new(
            zbus::fdo::Error::ServiceUnknown("org.freedesktop.secrets".to_owned())
        )))));
        // Anything else is a failure, said.
        assert!(!no_service(&io(std::io::ErrorKind::PermissionDenied)));
        assert!(!no_service(&io(std::io::ErrorKind::TimedOut)));
        assert!(!no_service(&dbus(zbus::Error::Failure("busy".to_owned()))));
        assert!(!no_service(&oo7::Error::DBus(oo7::dbus::Error::Dismissed)));
        assert!(!no_service(&dbus(zbus::Error::FDO(Box::new(
            zbus::fdo::Error::AccessDenied("no".to_owned())
        )))));
    }

    #[test]
    fn a_locked_collection_and_a_prompt_dismissed_are_a_locked_keyring() {
        use oo7::dbus::{Error, ServiceError};
        let refused = oo7::Error::DBus(Error::Service(ServiceError::IsLocked(
            "Cannot create an item in a locked collection".into(),
        )));
        assert!(matches!(trouble(refused), Trouble::Locked));
        // The user who dismisses the keyring's prompt leaves it locked: the same.
        let dismissed = oo7::Error::DBus(Error::Dismissed);
        assert!(matches!(trouble(dismissed), Trouble::Locked));
    }
}
