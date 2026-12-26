//! The `display.*` and `keyboard.*` methods (#439).

use std::sync::Arc;

use serde::Deserialize;

use super::{Display, Request};
use crate::rpc::Registry;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetParams {
    /// The connector (`HDMI-A-1`).
    monitor: String,
    /// `mirror`, `left`, `right` or `off`.
    #[serde(default)]
    placement: Option<String>,
    #[serde(default)]
    scale: Option<f64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MonitorParams {
    monitor: String,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct LayoutParams {
    /// The layout's index; the next one when absent.
    #[serde(default)]
    index: Option<usize>,
}

pub fn register(registry: &mut Registry, service: Arc<Display>) {
    let s = service.clone();
    registry.register("display.set", move |p: SetParams| {
        let s = s.clone();
        async move {
            s.set(
                &p.monitor,
                Request {
                    placement: p.placement,
                    scale: p.scale,
                },
            )
            .await
        }
    });

    let s = service.clone();
    registry.register("display.reset", move |p: MonitorParams| {
        let s = s.clone();
        async move { s.reset(&p.monitor).await }
    });

    let s = service.clone();
    registry.register("display.copyRule", move |p: MonitorParams| {
        let s = s.clone();
        async move { s.copy_rule(&p.monitor).await }
    });

    let s = service;
    registry.register("keyboard.setLayout", move |p: LayoutParams| {
        let s = s.clone();
        async move { s.set_layout(p.index).await }
    });
}
