//! The `badges.*` methods (docs/protocol.md): `badges.list`, every badge
//! with its owner, and the claims refused lately (`strata badges`).

use std::sync::Arc;

use serde::Deserialize;
use strata_ipc::RpcError;

use super::Badges;
use crate::rpc::Registry;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoParams {}

pub fn register(registry: &mut Registry, badges: Arc<Badges>) {
    registry.register("badges.list", move |_: NoParams| {
        let b = badges.clone();
        async move { Ok::<_, RpcError>(b.list()) }
    });
}
