// SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
// SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
// SPDX-FileCopyrightText: Copyright Contributors to the Lend8:Criteria
// SPDX-License-Identifier: Apache-2.0

//! OpenAPI document for Lend8:Criteria.

use crate::admin_ui;
use crate::handlers;
use utoipa::OpenApi;

/// The criteria service's HTTP contract.
#[derive(OpenApi)]
#[openapi(
    paths(
        handlers::health,
        handlers::save_criterion,
        handlers::list_criteria,
        handlers::get_criterion,
        handlers::match_deal,
        admin_ui::get_admin_ui,
        admin_ui::admin_overview,
        admin_ui::admin_criteria,
        admin_ui::admin_create_criterion,
        admin_ui::admin_settings,
    ),
    components(schemas(
        handlers::HealthBuild,
        handlers::NumericRange,
        handlers::CriterionApplicant,
        handlers::CriterionProperty,
        handlers::CriterionRequestedMortgage,
        handlers::CriterionFinancing,
        handlers::CriterionPlatform,
        handlers::CriterionView,
        handlers::CriterionBody,
        handlers::MatchBody,
        handlers::MatchResultView,
    )),
    tags(
        (name = "criteria", description = "Lend8:Criteria - lender criteria boxes and the deal match"),
        (name = "meta", description = "Liveness"),
        (name = "admin-ui", description = "SDUI admin UI"),
    )
)]
pub struct CriteriaOpenApi;
