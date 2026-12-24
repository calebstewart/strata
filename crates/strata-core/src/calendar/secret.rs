//! The calendars' addresses, in the login keyring (the Secret Service).
//! Each one is a password (anyone with it can read the calendar), so it is
//! kept nowhere else: not in the database, a part, an error or the log.

use std::future::Future;
use std::pin::Pin;

type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Why an address cannot be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unreadable {
    /// The keyring is locked. Reading never unlocks it: a background fetch
    /// has no business raising a prompt.
    Locked,
    /// No item for this calendar.
    Missing,
    Failed(String),
}

/// Where the addresses are kept: the keyring, or a fake in tests.
pub trait Secrets: Send + Sync {
    /// Stores `url` for calendar `id`. Unlocks the keyring if needed: this
    /// is the user adding a calendar.
    fn store<'a>(&'a self, id: &'a str, url: &'a str) -> Boxed<'a, Result<(), String>>;
    fn load<'a>(&'a self, id: &'a str) -> Boxed<'a, Result<String, Unreadable>>;
    /// Deletes calendar `id`'s address, or every calendar's for `None`.
    fn delete<'a>(&'a self, id: Option<&'a str>) -> Boxed<'a, Result<(), String>>;
}

const APPLICATION: (&str, &str) = ("application", "strata");
const KIND: (&str, &str) = ("kind", "calendar-ical");

fn attributes(id: Option<&str>) -> Vec<(&str, &str)> {
    let mut a = vec![APPLICATION, KIND];
    if let Some(id) = id {
        a.push(("calendar", id));
    }
    a
}

/// The login keyring.
pub struct Keyring;

async fn collection(unlock: bool) -> Result<oo7::dbus::Collection, Unreadable> {
    let service = oo7::dbus::Service::new()
        .await
        .map_err(|e| Unreadable::Failed(format!("cannot reach the keyring: {e}")))?;
    let collection = service
        .default_collection()
        .await
        .map_err(|e| Unreadable::Failed(format!("cannot open the keyring: {e}")))?;
    if collection.is_locked().await.unwrap_or(true) {
        if !unlock {
            return Err(Unreadable::Locked);
        }
        collection
            .unlock(None)
            .await
            .map_err(|e| Unreadable::Failed(format!("the keyring is locked: {e}")))?;
    }
    Ok(collection)
}

fn message(u: Unreadable) -> String {
    match u {
        Unreadable::Locked => "the keyring is locked".into(),
        Unreadable::Missing => "not in the keyring".into(),
        Unreadable::Failed(m) => m,
    }
}

impl Secrets for Keyring {
    fn store<'a>(&'a self, id: &'a str, url: &'a str) -> Boxed<'a, Result<(), String>> {
        Box::pin(async move {
            let c = collection(true).await.map_err(message)?;
            c.create_item(
                "strata calendar address",
                &attributes(Some(id)),
                url,
                true,
                None,
            )
            .await
            .map_err(|e| format!("cannot store the address in the keyring: {e}"))?;
            Ok(())
        })
    }

    fn load<'a>(&'a self, id: &'a str) -> Boxed<'a, Result<String, Unreadable>> {
        Box::pin(async move {
            let c = collection(false).await?;
            let items = c
                .search_items(&attributes(Some(id)))
                .await
                .map_err(|e| Unreadable::Failed(format!("cannot search the keyring: {e}")))?;
            let item = items.first().ok_or(Unreadable::Missing)?;
            let secret = item
                .secret()
                .await
                .map_err(|e| Unreadable::Failed(format!("cannot read the keyring: {e}")))?;
            String::from_utf8(secret.as_bytes().to_vec())
                .map_err(|_| Unreadable::Failed("the stored address is not text".into()))
        })
    }

    fn delete<'a>(&'a self, id: Option<&'a str>) -> Boxed<'a, Result<(), String>> {
        Box::pin(async move {
            let c = collection(true).await.map_err(message)?;
            let items = c
                .search_items(&attributes(id))
                .await
                .map_err(|e| format!("cannot search the keyring: {e}"))?;
            for item in items {
                item.delete(None)
                    .await
                    .map_err(|e| format!("cannot delete the address from the keyring: {e}"))?;
            }
            Ok(())
        })
    }
}
