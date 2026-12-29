//! Where the remote access bot's token is kept on Linux.

use strata_agents::remote::{TokenStore, TOKEN_ATTRIBUTES};

/// The login keyring, through the Secret Service.
pub struct Keyring;

impl TokenStore for Keyring {
    fn store(
        &self,
        token: String,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>> {
        Box::pin(async move {
            let collection = default_collection().await?;
            collection
                .create_item(
                    "strata remote access: Discord bot token",
                    &TOKEN_ATTRIBUTES.to_vec(),
                    token.as_str(),
                    true,
                    None,
                )
                .await
                .map_err(|e| format!("cannot store the token in the keyring: {e}"))?;
            Ok(())
        })
    }

    fn delete(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>> {
        Box::pin(async move {
            let collection = default_collection().await?;
            let items = collection
                .search_items(&TOKEN_ATTRIBUTES.to_vec())
                .await
                .map_err(|e| format!("cannot search the keyring: {e}"))?;
            for item in items {
                item.delete(None)
                    .await
                    .map_err(|e| format!("cannot delete the token from the keyring: {e}"))?;
            }
            Ok(())
        })
    }
}

async fn default_collection() -> Result<oo7::dbus::Collection, String> {
    let service = oo7::dbus::Service::new()
        .await
        .map_err(|e| format!("cannot reach the keyring (Secret Service): {e}"))?;
    let collection = service
        .default_collection()
        .await
        .map_err(|e| format!("cannot open the default keyring: {e}"))?;
    if collection.is_locked().await.unwrap_or(false) {
        collection
            .unlock(None)
            .await
            .map_err(|e| format!("the keyring is locked: {e}"))?;
    }
    Ok(collection)
}
