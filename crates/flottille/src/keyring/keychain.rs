//! The user's Keychain on macOS: a generic password by item, its attributes its account. What the
//! Keychain asks the user (its password, a leave for this program) is asked by [`Open::unlock`]
//! alone: everything else is refused at once instead, as a locked one is.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use core_foundation::data::CFData;
use security_framework::item::{
    ItemAddOptions, ItemAddValue, ItemClass, ItemSearchOptions, ItemUpdateOptions, update_item,
};
use security_framework::os::macos::keychain::SecKeychain;
use security_framework::passwords::{
    PasswordOptions, delete_generic_password, generic_password, set_generic_password_options,
};

use super::{Attributes, Read, Secret, Trouble};

/// What a machine with no keyring says: the vault keeps no secret anywhere else.
pub const NONE: &str = "this session has no Keychain (one opened over SSH may have none), and a \
                        vault entry is kept in the Keychain alone, never in a file";

/// The service every item of Flottille's is under.
const SERVICE: &str = "Flottille";

/// `errSecNotAvailable`, `errSecNoDefaultKeychain`, `errSecNoSuchKeychain`: no Keychain.
const ABSENT: [i32; 3] = [-25291, -25307, -25294];
/// `errSecInteractionNotAllowed`, `errSecInteractionRequired`, `errSecAuthFailed`,
/// `errSecUserCanceled`: the user would have had to answer, or did not.
const ASKS: [i32; 4] = [-25308, -25315, -25293, -128];
/// `errSecItemNotFound`.
const NOT_FOUND: i32 = -25300;
/// `errSecDuplicateItem`.
const ALREADY_THERE: i32 = -25299;

/// Whether the Keychain may ask the user is said for the whole process: one call at a time.
static ASKED: Mutex<()> = Mutex::new(());

/// Whether the user is being asked for the Keychain's password: it is locked until they answer, and
/// everything else says so at once rather than wait for them.
static ASKING: AtomicBool = AtomicBool::new(false);

/// The user is asked while this lives.
struct Asking;

impl Asking {
    /// `None` while they are asked already.
    fn begin() -> Option<Asking> {
        let first = ASKING.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst);
        first.ok()?;
        // What was under way before keeps the Keychain from asking: it ends first.
        drop(ASKED.lock().unwrap_or_else(PoisonError::into_inner));
        Some(Asking)
    }
}

impl Drop for Asking {
    fn drop(&mut self) {
        ASKING.store(false, Ordering::SeqCst);
    }
}

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    fn SecKeychainGetStatus(keychain: *const std::ffi::c_void, status: *mut u32) -> i32;
}
/// `kSecUnlockStateStatus`.
const UNLOCKED: u32 = 1;

/// The Keychain.
pub struct Open;

impl Open {
    pub async fn reached() -> Result<Open, Trouble> {
        quietly(|| SecKeychain::default().map(|_| Open)).await
    }

    /// Keeps `secret` under `attributes`: the Keychain holds one item by account, which is written
    /// over when it `replaces`, and left as it is when not. Two clients that keep one at the same
    /// moment then both find the first one's.
    pub async fn store(
        &self,
        label: &str,
        attributes: &Attributes<'_>,
        secret: Secret<'_>,
        replaces: bool,
    ) -> Result<(), Trouble> {
        let (label, account) = (label.to_owned(), account(attributes));
        let secret = zeroize::Zeroizing::new(match secret {
            Secret::Text(text) => text.as_bytes().to_vec(),
            Secret::Bytes(bytes) => bytes.to_vec(),
        });
        quietly(move || {
            if replaces {
                let mut options = PasswordOptions::new_generic_password(SERVICE, &account);
                options.set_label(&label);
                return set_generic_password_options(&secret, options);
            }
            let mut item = ItemAddOptions::new(ItemAddValue::Data {
                class: ItemClass::generic_password(),
                data: CFData::from_buffer(&secret),
            });
            item.set_service(SERVICE)
                .set_account_name(&account)
                .set_label(&label);
            match item.add() {
                Err(error) if error.code() == ALREADY_THERE => Ok(()),
                added => added,
            }
        })
        .await
    }

    /// The secret under `attributes`, or [`Trouble::Locked`] at once.
    pub async fn read(&self, attributes: &Attributes<'_>) -> Result<Option<Read>, Trouble> {
        let account = account(attributes);
        let read = quietly(move || {
            let options = PasswordOptions::new_generic_password(SERVICE, &account);
            found(generic_password(options))
        });
        Ok(read.await?.map(Read::new))
    }

    /// [`Open::read`]: one item alone has an account.
    pub async fn read_alone(&self, attributes: &Attributes<'_>) -> Result<Option<Read>, Trouble> {
        self.read(attributes).await
    }

    pub async fn delete(&self, attributes: &Attributes<'_>) -> Result<(), Trouble> {
        let account = account(attributes);
        let deleted = quietly(move || found(delete_generic_password(SERVICE, &account)));
        deleted.await.map(|_| ())
    }

    /// The item under `from` put under `to` with the label `label`, in one write, its secret never
    /// read; `false` when there is none.
    pub async fn rename(
        &self,
        (from, _was): (&Attributes<'_>, &str),
        (to, label): (&Attributes<'_>, &str),
    ) -> Result<bool, Trouble> {
        let (from, to, label) = (account(from), account(to), label.to_owned());
        let renamed = quietly(move || {
            let mut item = ItemSearchOptions::new();
            item.class(ItemClass::generic_password())
                .service(SERVICE)
                .account(&from);
            let mut update = ItemUpdateOptions::new();
            update.set_account_name(&to).set_label(&label);
            found(update_item(&item, &update))
        });
        Ok(renamed.await?.is_some())
    }

    pub async fn is_locked(&self) -> Result<bool, Trouble> {
        quietly(locked).await
    }

    /// Asks the user for the Keychain's password, with the system's own prompt, and waits for them.
    pub async fn unlock(&self) -> Result<(), Trouble> {
        blocking(|| {
            let _asking = Asking::begin().ok_or(Trouble::Locked)?;
            SecKeychain::default()
                .and_then(|mut keychain| keychain.unlock(None))
                .map_err(trouble)
        })
        .await
    }
}

fn locked() -> security_framework::base::Result<bool> {
    use core_foundation::base::TCFType as _;
    let keychain = SecKeychain::default()?;
    let mut status = 0;
    // SAFETY: a keychain held for the call, and a number of ours.
    match unsafe { SecKeychainGetStatus(keychain.as_CFTypeRef(), &mut status) } {
        0 => Ok(status & UNLOCKED == 0),
        code => Err(security_framework::base::Error::from_code(code)),
    }
}

/// The account of an item: its attributes, in their order.
fn account(attributes: &Attributes<'_>) -> String {
    let pairs: Vec<String> = attributes
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    pairs.join(",")
}

/// `None` for an item that is not there.
fn found<T>(
    result: security_framework::base::Result<T>,
) -> security_framework::base::Result<Option<T>> {
    match result {
        Err(error) if error.code() == NOT_FOUND => Ok(None),
        result => result.map(Some),
    }
}

/// `act`, the Keychain never asking the user anything meanwhile.
fn guarded<T>(act: impl FnOnce() -> security_framework::base::Result<T>) -> Result<T, Trouble> {
    let _one = ASKED.lock().unwrap_or_else(PoisonError::into_inner);
    if ASKING.load(Ordering::SeqCst) {
        return Err(Trouble::Locked);
    }
    let _quiet = SecKeychain::disable_user_interaction().map_err(trouble)?;
    act().map_err(trouble)
}

/// [`guarded`], off the runtime's thread.
async fn quietly<T: Send + 'static>(
    act: impl FnOnce() -> security_framework::base::Result<T> + Send + 'static,
) -> Result<T, Trouble> {
    blocking(|| guarded(act)).await
}

async fn blocking<T: Send + 'static>(
    act: impl FnOnce() -> Result<T, Trouble> + Send + 'static,
) -> Result<T, Trouble> {
    crate::timings::spawn_blocking(act)
        .await
        .unwrap_or_else(|error| Err(Trouble::Other(error.to_string())))
}

fn trouble(error: security_framework::base::Error) -> Trouble {
    match error.code() {
        code if ABSENT.contains(&code) => Trouble::Absent,
        // Unlocked, it keeps the item from this program: another build of Flottille's made it.
        code if ASKS.contains(&code) && locked().is_ok_and(|locked| !locked) => Trouble::Withheld,
        code if ASKS.contains(&code) => Trouble::Locked,
        _ => Trouble::Other(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_item_is_named_by_all_its_attributes() {
        let entry = [("application", "flottille"), ("flottille-entry", "deploy")];
        assert_eq!(
            account(&entry),
            "application=flottille,flottille-entry=deploy"
        );
    }

    #[test]
    fn a_keychain_that_would_ask_or_is_not_there_is_told_from_another_failure() {
        let of = |code| trouble(security_framework::base::Error::from_code(code));
        assert!(matches!(of(ABSENT[0]), Trouble::Absent));
        assert!(matches!(of(-50), Trouble::Other(_)));
    }

    #[test]
    fn while_the_user_is_asked_everything_else_is_answered_locked_at_once() {
        let asking = Asking::begin().unwrap();
        assert!(Asking::begin().is_none());
        // Answered before the Keychain is touched.
        let answered = guarded(|| -> security_framework::base::Result<()> { unreachable!() });
        assert!(matches!(answered, Err(Trouble::Locked)));
        drop(asking);
        assert!(!ASKING.load(Ordering::SeqCst));
    }

    /// By hand, on a machine whose Keychain is nobody's: no test of the suite touches the real one.
    #[tokio::test]
    #[ignore = "writes to the Keychain of the machine it runs on"]
    async fn the_keychain_keeps_renames_and_forgets_a_secret() {
        let keychain = Open::reached().await.unwrap();
        assert!(!keychain.is_locked().await.unwrap());
        let (one, other) = ([("flottille-test", "one")], [("flottille-test", "other")]);
        let kept = async |of: &Attributes<'_>| {
            let found = keychain.read(of).await.unwrap();
            found.map(|found| String::from_utf8(found.to_vec()).unwrap())
        };
        keychain
            .store("A test", &one, Secret::Text("first"), true)
            .await
            .unwrap();
        keychain
            .store("A test", &one, Secret::Bytes(b"second"), true)
            .await
            .unwrap();
        assert_eq!(kept(&one).await.as_deref(), Some("second"));
        // Kept already: the one that was there stays.
        keychain
            .store("A test", &one, Secret::Bytes(b"third"), false)
            .await
            .unwrap();
        assert_eq!(kept(&one).await.as_deref(), Some("second"));
        let renamed = keychain.rename((&one, "A test"), (&other, "Another"));
        assert!(renamed.await.unwrap());
        assert_eq!(kept(&one).await, None);
        assert_eq!(kept(&other).await.as_deref(), Some("second"));
        keychain.delete(&other).await.unwrap();
        assert_eq!(kept(&other).await, None);
        keychain.delete(&other).await.unwrap();
        keychain
            .store("A test", &one, Secret::Bytes(b"fourth"), false)
            .await
            .unwrap();
        assert_eq!(kept(&one).await.as_deref(), Some("fourth"));
        keychain.delete(&one).await.unwrap();
        let gone = keychain.rename((&one, "A test"), (&other, "Another"));
        assert!(!gone.await.unwrap());
    }
}
