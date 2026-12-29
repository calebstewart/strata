//! What every daemon built from this workspace needs, on any system: the RPC
//! registry and server, the state stream, the database, starting programs,
//! and cleaning markup. Nothing here knows a desktop.

pub mod config;
pub mod launch;
pub mod markup;
pub mod palette;
pub mod rpc;
pub mod spawn;
pub mod state;
pub mod store;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
pub mod timers;
