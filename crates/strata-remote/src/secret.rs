//! The bot's token, from the login keyring (the Secret Service), where
//! strata-core put it (`agent.remote.configure`, agents/remote.rs).

/// The item's attributes: strata-core's `remote::TOKEN_ATTRIBUTES`.
const ATTRIBUTES: [(&str, &str); 2] = [("application", "strata"), ("kind", "remote-discord-token")];

/// The token, or why it cannot be had. A locked keyring is not unlocked
/// from here: a background service has no business raising a prompt.
pub async fn token() -> Result<String, String> {
    let service = oo7::dbus::Service::new()
        .await
        .map_err(|e| format!("cannot reach the keyring: {e}"))?;
    let collection = service
        .default_collection()
        .await
        .map_err(|e| format!("cannot open the keyring: {e}"))?;
    if collection.is_locked().await.unwrap_or(true) {
        return Err("the keyring is locked: unlock it, and remote access starts".into());
    }
    let items = collection
        .search_items(&ATTRIBUTES.to_vec())
        .await
        .map_err(|e| format!("cannot search the keyring: {e}"))?;
    let item = items
        .first()
        .ok_or("no bot token in the keyring: set remote access up again")?;
    let secret = item
        .secret()
        .await
        .map_err(|e| format!("cannot read the token: {e}"))?;
    String::from_utf8(secret.as_bytes().to_vec()).map_err(|_| "the stored token is not text".into())
}
