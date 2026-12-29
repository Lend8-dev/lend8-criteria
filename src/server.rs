// SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
// SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
// SPDX-FileCopyrightText: Copyright Contributors to the Lend8:Criteria
// SPDX-License-Identifier: Apache-2.0

//! Axum server setup for Lend8:Criteria - state binding and routes
//! (`DESIGN.md` §4).

use crate::handlers::{self, AppState};
use axum::routing::{get, post};

/// Build the criteria service state from the shell core.
pub async fn build_state(core: sentin8::shell::ServiceCore) -> anyhow::Result<AppState> {
    let config = crate::config::CriteriaConfig::from_env();
    let workload_registry = match sentin8::auth::workload_registry::WorkloadMap::boot_load(
        "lend8:criteria",
    )
    .await
    {
        Ok(map) => map,
        Err(error) => {
            tracing::warn!(%error, "criteria: workload registry map unavailable at boot - certificate fallback fails closed");
            sentin8::auth::workload_registry::WorkloadMap::boot_load_empty("lend8:criteria")
        }
    };
    // The Bus consumer needs a certificate-presenting Bus client. Retries
    // while the fleet boots; a missing client leaves the consumer off.
    let bus_client = match sentin8::bus::client::BusClient::for_workload(
        &config.sentin8_bus_url,
        &config.sentin8_auth_issuer,
        "lend8:criteria",
    )
    .await
    {
        Ok(client) => Some(client),
        Err(error) => {
            tracing::warn!(%error, "criteria: bus client unavailable at boot - bus consumer disabled");
            None
        }
    };
    let state = AppState {
        config: std::sync::Arc::new(config),
        pool: core.pool.clone(),
        policy: core.admin.policy.clone(),
        workload_registry,
    };
    if let Some(bus_client) = bus_client {
        crate::consumers::spawn(state.pool.clone(), bus_client);
    }
    Ok(state)
}

/// Add criteria routes onto the shell router.
pub fn routes(router: axum::Router<AppState>) -> axum::Router<AppState> {
    router
        .route("/v1/health", get(handlers::health))
        .route(
            "/v1/criteria",
            get(handlers::list_criteria).post(handlers::save_criterion),
        )
        .route("/v1/criteria/match", post(handlers::match_deal))
        .route("/v1/criteria/{id}", get(handlers::get_criterion))
        // Operator surface (SDUI, DESIGN.md §4)
        .route("/v1/admin/ui/{*page}", get(crate::admin_ui::get_admin_ui))
        .route("/v1/admin/overview", get(crate::admin_ui::admin_overview))
        .route(
            "/v1/admin/criteria",
            get(crate::admin_ui::admin_criteria).post(crate::admin_ui::admin_create_criterion),
        )
        .route("/v1/admin/settings", get(crate::admin_ui::admin_settings))
}
