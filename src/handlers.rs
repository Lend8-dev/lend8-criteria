// SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
// SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
// SPDX-FileCopyrightText: Copyright Contributors to the Lend8:Criteria
// SPDX-License-Identifier: Apache-2.0

//! Lend8:Criteria HTTP handlers - the full lender criterion and the
//! partial-credit deal match (`DESIGN.md` §4).

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use serde::{Deserialize, Serialize};
use sqlx::Row;
use uuid::Uuid;

use crate::config::CriteriaConfig;
use crate::policy::Engine;

/// Shared application state bound into the shell.
#[derive(Clone)]
pub struct AppState {
    /// Criteria configuration.
    pub config: Arc<CriteriaConfig>,
    /// Capped PostgreSQL pool.
    pub pool: sqlx::PgPool,
    /// Shield policy engine - step 5 is the only gate.
    pub policy: Arc<Engine>,
    /// Certificate workload map for bearer-first fallback authentication.
    pub workload_registry: sentin8::auth::workload_registry::WorkloadMap,
}

/// Liveness payload returned by `GET /v1/health`.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct HealthBuild {
    /// `ok` while the process is live.
    pub status: String,
    /// Service short name.
    pub service: String,
    /// Build identity.
    pub version: String,
    /// Build hash.
    pub build: String,
}

/// A numeric range on a criterion.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct NumericRange {
    /// Lower bound.
    pub min: Option<f64>,
    /// Upper bound.
    pub max: Option<f64>,
}

impl NumericRange {
    /// Whether the range is empty (both bounds absent).
    pub fn is_empty(&self) -> bool {
        self.min.is_none() && self.max.is_none()
    }

    /// Whether the range is well formed (`min <= max` when both present).
    pub fn is_well_formed(&self) -> bool {
        match (self.min, self.max) {
            (Some(min), Some(max)) => min <= max,
            _ => true,
        }
    }

    /// Whether a value falls inside the range, inclusive on both bounds.
    pub fn contains(&self, value: f64) -> bool {
        if !self.is_well_formed() {
            return false;
        }
        let above = self.min.map_or(true, |min| value >= min);
        let below = self.max.map_or(true, |max| value <= max);
        above && below
    }

    /// Score a value against the range, mirroring the legacy rule set.
    ///
    /// `None` (no value supplied) earns partial credit `0.5`; inside the
    /// range earns `1.0`; below the minimum earns `value / min`; above the
    /// maximum earns `max / value`; a malformed range scores `0.0`.
    pub fn score(&self, value: Option<f64>) -> f64 {
        if !self.is_well_formed() {
            return 0.0;
        }
        if self.is_empty() {
            return 1.0;
        }
        let Some(value) = value else {
            return 0.5;
        };
        if self.contains(value) {
            return 1.0;
        }
        if let Some(min) = self.min {
            if value < min && min > 0.0 {
                return (value / min).clamp(0.0, 1.0);
            }
        }
        if let Some(max) = self.max {
            if value > max && value > 0.0 {
                return (max / value).clamp(0.0, 1.0);
            }
        }
        0.0
    }
}

/// The applicant block of a criterion.
///
/// Every member is optional on the wire (`#[serde(default)]`): the OpenAPI
/// schema declares no required fields and an omitted member means "not
/// constrained". Without the attribute a partial block - the shape a caller
/// sends when it bounds only one dimension - failed deserialization with 422
/// before `validate_criterion` could answer 400 for a malformed range.
#[derive(Debug, Clone, Default, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct CriterionApplicant {
    /// Allowed residency statuses; empty means unconstrained.
    pub residency_status: Vec<String>,
    /// Allowed income types; empty means unconstrained.
    pub income_type: Vec<String>,
    /// Yearly income range.
    pub income_yearly: NumericRange,
    /// Credit score range.
    pub credit_score: NumericRange,
    /// GDS range.
    pub gds: NumericRange,
    /// TDS range.
    pub tds: NumericRange,
}

/// The property block of a criterion.
#[derive(Debug, Clone, Default, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct CriterionProperty {
    /// Allowed address fragments; empty means unconstrained.
    pub address: Vec<String>,
    /// Allowed property types; empty means unconstrained.
    #[serde(rename = "type")]
    pub property_type: Vec<String>,
    /// Property value range.
    pub value: NumericRange,
    /// Allowed property usages; empty means unconstrained.
    pub property_usage: Vec<String>,
    /// Allowed property features; empty means unconstrained.
    pub features: Vec<String>,
    /// Living space range.
    pub living_space: NumericRange,
    /// Lot size range.
    pub lot_size: NumericRange,
}

/// The requested-mortgage block of a criterion.
#[derive(Debug, Clone, Default, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct CriterionRequestedMortgage {
    /// Allowed deal types; empty means unconstrained.
    #[serde(rename = "type")]
    pub deal_type: Vec<String>,
    /// Allowed purposes; empty means unconstrained.
    pub purpose: Vec<String>,
    /// Allowed charge positions; empty means unconstrained.
    pub mortgage_charge: Vec<String>,
    /// Allowed charge types; empty means unconstrained.
    pub mortgage_charge_type: Vec<String>,
    /// Allowed collateral-charge flags; empty means unconstrained.
    pub collateral_charge: Vec<String>,
    /// Amount range.
    pub amount: NumericRange,
    /// LTV range.
    pub ltv: NumericRange,
}

/// The financing block of a criterion.
#[derive(Debug, Clone, Default, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct CriterionFinancing {
    /// Requested mortgage constraints.
    pub requested_mortgage: CriterionRequestedMortgage,
}

/// The platform block of a criterion.
#[derive(Debug, Clone, Default, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct CriterionPlatform {
    /// Environments the criterion applies to.
    pub environments: Vec<String>,
}

/// A lender criterion as returned by the reads.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CriterionView {
    /// Criterion identifier.
    pub id: Uuid,
    /// The lender who owns the criterion.
    pub lender_id: Uuid,
    /// Criterion display name.
    pub name: String,
    /// Whether the criterion is active.
    pub active: bool,
    /// Applicant constraints.
    pub applicant: CriterionApplicant,
    /// Property constraints.
    pub property: CriterionProperty,
    /// Financing constraints.
    pub financing: CriterionFinancing,
    /// Platform constraints.
    pub platform: CriterionPlatform,
}

/// A criterion save body.
#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CriterionBody {
    /// The lender who owns the criterion.
    pub lender_id: Uuid,
    /// Criterion display name.
    pub name: String,
    /// Whether the criterion is active.
    pub active: Option<bool>,
    /// Applicant constraints.
    pub applicant: Option<CriterionApplicant>,
    /// Property constraints.
    pub property: Option<CriterionProperty>,
    /// Financing constraints.
    pub financing: Option<CriterionFinancing>,
    /// Platform constraints.
    pub platform: Option<CriterionPlatform>,
}

/// A match evaluation request: the deal summary to score.
#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct MatchBody {
    /// The deal being scored.
    pub mortgage_id: Uuid,
    /// Applicant credit score summary.
    pub credit_score: Option<f64>,
    /// Applicant yearly income summary.
    pub income_yearly: Option<f64>,
    /// Applicant GDS ratio summary.
    pub gds: Option<f64>,
    /// Applicant TDS ratio summary.
    pub tds: Option<f64>,
    /// Applicant residency status.
    pub residency_status: Option<String>,
    /// Applicant income type.
    pub income_type: Option<String>,
    /// Property value.
    pub property_value: Option<f64>,
    /// Property type.
    pub property_type: Option<String>,
    /// Property usage.
    pub property_usage: Option<String>,
    /// Property features.
    ///
    /// Optional on the wire: the OpenAPI schema lists only `mortgage_id`,
    /// `amount` and `ltv` as required (serde treats the `Option` fields as
    /// optional by default, a bare `Vec` is not), so a caller that sends the
    /// required trio without a feature list must still reach the match.
    #[serde(default)]
    pub property_features: Vec<String>,
    /// Living space.
    pub living_space: Option<f64>,
    /// Lot size.
    pub lot_size: Option<f64>,
    /// Requested mortgage amount.
    pub amount: f64,
    /// Requested loan-to-value ratio.
    pub ltv: f64,
    /// Requested purpose.
    pub purpose: Option<String>,
    /// Requested charge position.
    pub mortgage_charge: Option<String>,
    /// Requested charge type.
    pub mortgage_charge_type: Option<String>,
    /// Collateral charge flag.
    pub collateral_charge: Option<bool>,
    /// Deal environment.
    pub environment: Option<String>,
}

/// A match result: one criterion that matched a deal.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct MatchResultView {
    /// Criterion identifier.
    pub criterion_id: Uuid,
    /// Match ratio in `(0, 1]`, rounded to six decimals.
    pub score: f64,
}

/// Criterion list query.
#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct CriterionQuery {
    /// Filter by lender.
    pub lender_id: Option<Uuid>,
    /// Filter by active flag.
    pub active: Option<bool>,
    /// Maximum rows returned (default 100).
    pub limit: Option<i64>,
}

/// Whether a submitted value is in an allowed set (empty set is unconstrained).
fn enum_score(allowed: &[String], value: Option<&str>) -> f64 {
    if allowed.is_empty() {
        return 1.0;
    }
    let Some(value) = value else {
        return 0.5;
    };
    let wanted = value.trim().to_lowercase();
    if allowed.iter().any(|a| a.trim().to_lowercase() == wanted) {
        1.0
    } else {
        0.0
    }
}

/// Evaluate one criterion against a deal summary.
///
/// Returns the match ratio in `(0, 1]` or `-1.0` when no block matched (the
/// legacy "no match" sentinel). A criterion with no environment constraint
/// never matches. Every constrained dimension contributes `1.0` for a match,
/// partial credit for a near miss and `0.5` for a missing value; a dimension
/// that fails outright returns `-1.0`.
pub fn match_criterion(criterion: &CriterionView, deal: &MatchBody) -> f64 {
    // Platform environment gate: the legacy rule required an environment set
    // and a match. A criterion scoped to particular environments only applies
    // within them.
    if !criterion.platform.environments.is_empty() {
        let env = deal.environment.as_deref().map(str::trim).unwrap_or("");
        let env_ok = criterion
            .platform
            .environments
            .iter()
            .any(|e| e.trim().eq_ignore_ascii_case(env));
        if !env_ok {
            return -1.0;
        }
    }

    let mut total: f64 = 0.0;
    let mut count: f64 = 0.0;

    // Applicant block.
    let a = &criterion.applicant;
    let mut applicant_dims = 0.0;
    if !a.residency_status.is_empty() {
        applicant_dims += 1.0;
    }
    if !a.income_type.is_empty() {
        applicant_dims += 1.0;
    }
    if !a.income_yearly.is_empty() {
        applicant_dims += 1.0;
    }
    if !a.credit_score.is_empty() {
        applicant_dims += 1.0;
    }
    if !a.gds.is_empty() {
        applicant_dims += 1.0;
    }
    if !a.tds.is_empty() {
        applicant_dims += 1.0;
    }
    if applicant_dims > 0.0 {
        total += applicant_dims;
        let scores = [
            enum_score(&a.residency_status, deal.residency_status.as_deref()),
            enum_score(&a.income_type, deal.income_type.as_deref()),
            a.income_yearly.score(deal.income_yearly),
            a.credit_score.score(deal.credit_score),
            a.gds.score(deal.gds),
            a.tds.score(deal.tds),
        ];
        for (index, score) in scores.into_iter().enumerate() {
            let constrained = match index {
                0 => !a.residency_status.is_empty(),
                1 => !a.income_type.is_empty(),
                2 => !a.income_yearly.is_empty(),
                3 => !a.credit_score.is_empty(),
                4 => !a.gds.is_empty(),
                _ => !a.tds.is_empty(),
            };
            if constrained {
                if score <= 0.0 {
                    return -1.0;
                }
                count += score;
            }
        }
    }

    // Property block.
    let p = &criterion.property;
    let property_dims = (!p.address.is_empty()) as u32
        + (!p.property_type.is_empty()) as u32
        + (!p.value.is_empty()) as u32
        + (!p.property_usage.is_empty()) as u32
        + (!p.features.is_empty()) as u32
        + (!p.living_space.is_empty()) as u32
        + (!p.lot_size.is_empty()) as u32;
    if property_dims > 0 {
        total += property_dims as f64;
        if !p.address.is_empty() {
            // The deal summary carries no address fragment; treat as missing.
            count += 0.5;
        }
        if !p.property_type.is_empty() {
            let s = enum_score(&p.property_type, deal.property_type.as_deref());
            if s <= 0.0 {
                return -1.0;
            }
            count += s;
        }
        if !p.value.is_empty() {
            let s = p.value.score(deal.property_value);
            if s <= 0.0 {
                return -1.0;
            }
            count += s;
        }
        if !p.property_usage.is_empty() {
            let s = enum_score(&p.property_usage, deal.property_usage.as_deref());
            if s <= 0.0 {
                return -1.0;
            }
            count += s;
        }
        if !p.features.is_empty() {
            if deal.property_features.is_empty() {
                count += 0.5;
            } else {
                let wanted: Vec<String> = p
                    .features
                    .iter()
                    .map(|f| f.trim().to_lowercase())
                    .collect();
                let hit = deal.property_features.iter().any(|f| {
                    wanted.iter().any(|w| f.to_lowercase().contains(w.as_str()))
                });
                if !hit {
                    return -1.0;
                }
                count += 1.0;
            }
        }
        if !p.living_space.is_empty() {
            let s = p.living_space.score(deal.living_space);
            if s <= 0.0 {
                return -1.0;
            }
            count += s;
        }
        if !p.lot_size.is_empty() {
            let s = p.lot_size.score(deal.lot_size);
            if s <= 0.0 {
                return -1.0;
            }
            count += s;
        }
    }

    // Financing block.
    let f = &criterion.financing.requested_mortgage;
    let finance_dims = (!f.deal_type.is_empty()) as u32
        + (!f.purpose.is_empty()) as u32
        + (!f.mortgage_charge.is_empty()) as u32
        + (!f.mortgage_charge_type.is_empty()) as u32
        + (!f.collateral_charge.is_empty()) as u32
        + (!f.amount.is_empty()) as u32
        + (!f.ltv.is_empty()) as u32;
    if finance_dims > 0 {
        total += finance_dims as f64;
        if !f.deal_type.is_empty() {
            // The deal summary carries no deal type; treat as missing.
            count += 0.5;
        }
        if !f.purpose.is_empty() {
            let s = enum_score(&f.purpose, deal.purpose.as_deref());
            if s <= 0.0 {
                return -1.0;
            }
            count += s;
        }
        if !f.mortgage_charge.is_empty() {
            let s = enum_score(&f.mortgage_charge, deal.mortgage_charge.as_deref());
            if s <= 0.0 {
                return -1.0;
            }
            count += s;
        }
        if !f.mortgage_charge_type.is_empty() {
            let s = enum_score(&f.mortgage_charge_type, deal.mortgage_charge_type.as_deref());
            if s <= 0.0 {
                return -1.0;
            }
            count += s;
        }
        if !f.collateral_charge.is_empty() {
            let value = deal.collateral_charge.map(|v| if v { "true" } else { "false" });
            let s = enum_score(&f.collateral_charge, value);
            if s <= 0.0 {
                return -1.0;
            }
            count += s;
        }
        if !f.amount.is_empty() {
            let s = f.amount.score(Some(deal.amount));
            if s <= 0.0 {
                return -1.0;
            }
            count += s;
        }
        if !f.ltv.is_empty() {
            let s = f.ltv.score(Some(deal.ltv));
            if s <= 0.0 {
                return -1.0;
            }
            count += s;
        }
    }

    if total == 0.0 {
        return -1.0;
    }
    (count / total).clamp(0.0, 1.0)
}

/// Validate a criterion save body.
pub fn validate_criterion(body: &CriterionBody) -> Result<(), String> {
    if body.name.trim().is_empty() {
        return Err("name is required".into());
    }
    if let Some(a) = &body.applicant {
        for (name, range) in [
            ("income_yearly", a.income_yearly),
            ("credit_score", a.credit_score),
            ("gds", a.gds),
            ("tds", a.tds),
        ] {
            if !range.is_well_formed() {
                return Err(format!("applicant.{name} range must have min <= max"));
            }
        }
    }
    if let Some(p) = &body.property {
        for (name, range) in [
            ("value", p.value),
            ("living_space", p.living_space),
            ("lot_size", p.lot_size),
        ] {
            if !range.is_well_formed() {
                return Err(format!("property.{name} range must have min <= max"));
            }
        }
    }
    if let Some(f) = &body.financing {
        let r = &f.requested_mortgage;
        for (name, range) in [("amount", r.amount), ("ltv", r.ltv)] {
            if !range.is_well_formed() {
                return Err(format!("financing.requested_mortgage.{name} range must have min <= max"));
            }
        }
    }
    Ok(())
}

/// Save or update a criterion.
///
/// Idempotent on `(env_id, lender_id, name)`; the saved criterion writes
/// `lend8:criteria:criterion:saved` to the outbox in the same transaction.
///
/// # Errors
/// Returns `400` for an invalid body, `403` when the caller lacks the write
/// scope.
#[utoipa::path(
    post,
    path = "/v1/criteria",
    request_body = CriterionBody,
    responses(
        (status = 200, description = "Stored criterion", body = CriterionView),
        (status = 400, description = "Invalid criterion"),
        (status = 403, description = "Missing lend8:criteria:criteria:write")
    ),
    security(("lend8:criteria:criteria:write" = [])),
    tag = "criteria"
)]
pub async fn save_criterion(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CriterionBody>,
) -> Result<Json<CriterionView>, (StatusCode, String)> {
    let a = authorize(&state, &headers, "lend8:criteria:criteria:write").await?;
    validate_criterion(&body).map_err(|error| (StatusCode::BAD_REQUEST, error))?;
    let id = Uuid::new_v4();
    let applicant = serde_json::to_value(body.applicant.clone().unwrap_or_default())
        .unwrap_or_else(|_| serde_json::json!({}));
    let property = serde_json::to_value(body.property.clone().unwrap_or_default())
        .unwrap_or_else(|_| serde_json::json!({}));
    let financing = serde_json::to_value(body.financing.clone().unwrap_or_default())
        .unwrap_or_else(|_| serde_json::json!({}));
    let platform = serde_json::to_value(body.platform.clone().unwrap_or_default())
        .unwrap_or_else(|_| serde_json::json!({}));
    let mut conn = state.pool.begin().await.map_err(err_db)?;
    set_tenant_context(&mut conn, a.env_id())
        .await
        .map_err(err_db)?;
    let row = sqlx::query(
        "INSERT INTO criteria.criteria \
         (id, env_id, lender_id, name, active, applicant, property, financing, platform) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) \
         ON CONFLICT (env_id, lender_id, name) DO UPDATE SET \
           active = EXCLUDED.active, applicant = EXCLUDED.applicant, \
           property = EXCLUDED.property, financing = EXCLUDED.financing, \
           platform = EXCLUDED.platform, updated_at = now() \
         RETURNING id, lender_id, name, active, applicant, property, financing, platform",
    )
    .bind(id)
    .bind(a.env_id())
    .bind(body.lender_id)
    .bind(body.name.trim())
    .bind(body.active.unwrap_or(true))
    .bind(&applicant)
    .bind(&property)
    .bind(&financing)
    .bind(&platform)
    .fetch_one(&mut *conn)
    .await
    .map_err(err_db)?;

    let criterion_id: Uuid = row.get("id");
    let payload = serde_json::json!({
        "criterion_id": criterion_id,
        "lender_id": body.lender_id,
        "name": body.name.trim(),
    });
    sentin8::bus::outbox::insert_outbox_row(
        &mut *conn,
        a.env_id(),
        "criteria",
        "lend8:criteria:criterion:saved",
        &payload,
    )
    .await
    .map_err(|_| err_db(()))?;

    let audit = sentin8::audit::AuditEvent::builder()
        .service("lend8:criteria")
        .action(sentin8::audit::AuditAction::Create)
        .resource("criterion", criterion_id.to_string())
        .actor(a.subject(), "user")
        .tenant(sentin8::config::SYSTEM_ORG_ID, a.env_id())
        .correlation_id(String::new())
        .message("criterion saved")
        .details(payload)
        .build();
    sentin8::audit::journal_insert(&mut *conn, &audit)
        .await
        .map_err(err_db)?;

    conn.commit().await.map_err(err_db)?;
    Ok(Json(row_to_criterion(row)))
}

/// List criteria, newest first.
///
/// # Errors
/// Returns `403` when the caller lacks the read scope.
#[utoipa::path(
    get,
    path = "/v1/criteria",
    params(CriterionQuery),
    responses(
        (status = 200, description = "Criteria", body = Vec<CriterionView>),
        (status = 403, description = "Missing lend8:criteria:criteria:read")
    ),
    security(("lend8:criteria:criteria:read" = [])),
    tag = "criteria"
)]
pub async fn list_criteria(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<CriterionQuery>,
) -> Result<Json<Vec<CriterionView>>, (StatusCode, String)> {
    let a = authorize(&state, &headers, "lend8:criteria:criteria:read").await?;
    let mut conn = state.pool.begin().await.map_err(err_db)?;
    set_tenant_context(&mut conn, a.env_id())
        .await
        .map_err(err_db)?;
    let limit = query.limit.unwrap_or(100).clamp(1, 200);
    let rows = sqlx::query(
        "SELECT id, lender_id, name, active, applicant, property, financing, platform \
         FROM criteria.criteria WHERE env_id = $1 \
           AND ($2::UUID IS NULL OR lender_id = $2) \
           AND ($3::BOOLEAN IS NULL OR active = $3) \
         ORDER BY updated_at DESC LIMIT $4",
    )
    .bind(a.env_id())
    .bind(query.lender_id)
    .bind(query.active)
    .bind(limit)
    .fetch_all(&mut *conn)
    .await
    .map_err(err_db)?;
    conn.commit().await.map_err(err_db)?;
    let out = rows.into_iter().map(row_to_criterion).collect();
    Ok(Json(out))
}

/// Read one criterion by identifier.
///
/// # Errors
/// Returns `404` when the criterion does not exist, `403` when the caller
/// lacks the read scope.
#[utoipa::path(
    get,
    path = "/v1/criteria/{id}",
    params(("id" = Uuid, Path, description = "Criterion identifier")),
    responses(
        (status = 200, description = "Criterion", body = CriterionView),
        (status = 404, description = "Criterion not found"),
        (status = 403, description = "Missing lend8:criteria:criteria:read")
    ),
    security(("lend8:criteria:criteria:read" = [])),
    tag = "criteria"
)]
pub async fn get_criterion(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Json<CriterionView>, (StatusCode, String)> {
    let a = authorize(&state, &headers, "lend8:criteria:criteria:read").await?;
    let mut conn = state.pool.begin().await.map_err(err_db)?;
    set_tenant_context(&mut conn, a.env_id())
        .await
        .map_err(err_db)?;
    let row = sqlx::query(
        "SELECT id, lender_id, name, active, applicant, property, financing, platform \
         FROM criteria.criteria WHERE env_id = $1 AND id = $2",
    )
    .bind(a.env_id())
    .bind(id)
    .fetch_optional(&mut *conn)
    .await
    .map_err(err_db)?;
    conn.commit().await.map_err(err_db)?;
    let Some(row) = row else {
        return Err((StatusCode::NOT_FOUND, "criterion not found".into()));
    };
    Ok(Json(row_to_criterion(row)))
}

/// Match a deal against every active criterion.
///
/// The matched criteria are written to `criteria.criteria_matches` and a
/// `lend8:criteria:match:recorded` event is written to the outbox in the same
/// transaction.
///
/// # Errors
/// Returns `400` for an invalid deal summary, `403` when the caller lacks the
/// write scope.
#[utoipa::path(
    post,
    path = "/v1/criteria/match",
    request_body = MatchBody,
    responses(
        (status = 200, description = "Matched criteria", body = Vec<MatchResultView>),
        (status = 400, description = "Invalid deal summary"),
        (status = 403, description = "Missing lend8:criteria:criteria:write")
    ),
    security(("lend8:criteria:criteria:write" = [])),
    tag = "criteria"
)]
pub async fn match_deal(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<MatchBody>,
) -> Result<Json<Vec<MatchResultView>>, (StatusCode, String)> {
    let a = authorize(&state, &headers, "lend8:criteria:criteria:write").await?;
    if body.amount <= 0.0 || !(0.0..=100.0).contains(&body.ltv) {
        return Err((StatusCode::BAD_REQUEST, "invalid deal amount or ltv".into()));
    }
    let mut conn = state.pool.begin().await.map_err(err_db)?;
    set_tenant_context(&mut conn, a.env_id())
        .await
        .map_err(err_db)?;
    let rows = sqlx::query(
        "SELECT id, lender_id, name, active, applicant, property, financing, platform \
         FROM criteria.criteria WHERE env_id = $1 AND active = true ORDER BY name LIMIT 500",
    )
    .bind(a.env_id())
    .fetch_all(&mut *conn)
    .await
    .map_err(err_db)?;

    let mut results: Vec<MatchResultView> = Vec::new();
    for row in rows {
        let criterion = row_to_criterion(row);
        let raw = match_criterion(&criterion, &body);
        if raw <= 0.0 {
            continue;
        }
        let score = (raw * 1_000_000.0).round() / 1_000_000.0;
        sqlx::query(
            "INSERT INTO criteria.criteria_matches (env_id, mortgage_id, criterion_id, score) \
             VALUES ($1, $2, $3, $4) \
             ON CONFLICT (env_id, mortgage_id, criterion_id) DO UPDATE SET \
               score = EXCLUDED.score, recorded_at = now()",
        )
        .bind(a.env_id())
        .bind(body.mortgage_id)
        .bind(criterion.id)
        .bind(score)
        .execute(&mut *conn)
        .await
        .map_err(err_db)?;
        results.push(MatchResultView {
            criterion_id: criterion.id,
            score,
        });
    }

    let payload = serde_json::json!({
        "mortgage_id": body.mortgage_id,
        "matched": results.len(),
        "criteria": results.iter().map(|r| r.criterion_id.to_string()).collect::<Vec<_>>(),
    });
    sentin8::bus::outbox::insert_outbox_row(
        &mut *conn,
        a.env_id(),
        "criteria",
        "lend8:criteria:match:recorded",
        &payload,
    )
    .await
    .map_err(|_| err_db(()))?;

    conn.commit().await.map_err(err_db)?;
    Ok(Json(results))
}

/// Map a criterion row into its wire view.
fn row_to_criterion(row: sqlx::postgres::PgRow) -> CriterionView {
    let applicant: serde_json::Value = row.get("applicant");
    let property: serde_json::Value = row.get("property");
    let financing: serde_json::Value = row.get("financing");
    let platform: serde_json::Value = row.get("platform");
    CriterionView {
        id: row.get("id"),
        lender_id: row.get("lender_id"),
        name: row.get("name"),
        active: row.get("active"),
        applicant: serde_json::from_value(applicant).unwrap_or_default(),
        property: serde_json::from_value(property).unwrap_or_default(),
        financing: serde_json::from_value(financing).unwrap_or_default(),
        platform: serde_json::from_value(platform).unwrap_or_default(),
    }
}

/// Set the transaction-local tenant context on a connection.
async fn set_tenant_context(
    conn: &mut sqlx::PgConnection,
    env_id: Uuid,
) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT sentin8_set_tenant_context($1)")
        .bind(env_id)
        .execute(conn)
        .await
        .map(|_| ())
}

/// Map a database failure to a sanitized HTTP 500.
fn err_db<E>(_: E) -> (StatusCode, String) {
    (StatusCode::INTERNAL_SERVER_ERROR, "database error".into())
}

/// Authorize one criteria action after identity verification.
async fn authorize(
    state: &AppState,
    headers: &HeaderMap,
    action: &str,
) -> Result<crate::auth::AuthContext, (StatusCode, String)> {
    let a = crate::auth::verify(&state.workload_registry, &state.config, headers).await?;
    crate::policy::require(
        &state.policy,
        &a,
        headers,
        sentin8::shield::EvalTarget::new(action),
    )
    .await?;
    Ok(a)
}

/// Liveness probe for Captain.
#[utoipa::path(
    get,
    path = "/v1/health",
    responses((status = 200, description = "Liveness", body = HealthBuild)),
    tag = "meta"
)]
pub async fn health() -> Json<HealthBuild> {
    Json(HealthBuild {
        status: "ok".into(),
        service: "criteria".into(),
        version: sentin8::build_info::id(),
        build: sentin8::build_info::build_hash().to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn criterion() -> CriterionView {
        CriterionView {
            id: Uuid::new_v4(),
            lender_id: Uuid::new_v4(),
            name: "Prime five-year".into(),
            active: true,
            applicant: CriterionApplicant {
                residency_status: vec!["Citizen".into()],
                income_type: vec!["Salary".into()],
                income_yearly: NumericRange { min: Some(60_000.0), max: None },
                credit_score: NumericRange { min: Some(680.0), max: Some(900.0) },
                gds: NumericRange { min: None, max: Some(40.0) },
                tds: NumericRange { min: None, max: Some(44.0) },
            },
            property: CriterionProperty {
                property_type: vec!["Detached".into()],
                value: NumericRange { min: Some(100_000.0), max: None },
                property_usage: vec![],
                address: vec![],
                features: vec![],
                living_space: NumericRange::default(),
                lot_size: NumericRange::default(),
            },
            financing: CriterionFinancing {
                requested_mortgage: CriterionRequestedMortgage {
                    purpose: vec!["Purchase".into()],
                    amount: NumericRange { min: None, max: Some(1_000_000.0) },
                    ltv: NumericRange { min: None, max: Some(80.0) },
                    ..Default::default()
                },
            },
            platform: CriterionPlatform {
                environments: vec!["ca_prod".into()],
            },
        }
    }

    fn deal() -> MatchBody {
        MatchBody {
            mortgage_id: Uuid::new_v4(),
            credit_score: Some(720.0),
            income_yearly: Some(120_000.0),
            gds: Some(35.0),
            tds: Some(42.0),
            residency_status: Some("Citizen".into()),
            income_type: Some("Salary".into()),
            property_value: Some(600_000.0),
            property_type: Some("Detached".into()),
            property_usage: None,
            property_features: vec![],
            living_space: None,
            lot_size: None,
            amount: 480_000.0,
            ltv: 80.0,
            purpose: Some("Purchase".into()),
            mortgage_charge: None,
            mortgage_charge_type: None,
            collateral_charge: None,
            environment: Some("ca_prod".into()),
        }
    }

    #[test]
    fn a_matching_deal_scores_one() {
        let score = match_criterion(&criterion(), &deal());
        assert!((score - 1.0).abs() < 1e-9, "expected 1.0 got {score}");
    }

    #[test]
    fn a_failing_enum_yields_no_match() {
        let mut d = deal();
        d.residency_status = Some("Non-Resident".into());
        assert_eq!(match_criterion(&criterion(), &d), -1.0);
    }

    #[test]
    fn a_near_miss_range_earns_partial_credit() {
        let mut d = deal();
        d.credit_score = Some(600.0);
        let score = match_criterion(&criterion(), &d);
        // 600/680 partial credit on the credit score, rest matched => 8.88/9
        assert!(score > 0.9 && score < 1.0, "expected partial score got {score}");
    }

    #[test]
    fn a_missing_value_earns_partial_credit() {
        let mut c = criterion();
        c.applicant.residency_status.clear();
        c.applicant.income_type.clear();
        c.property.property_type.clear();
        c.property.value = NumericRange::default();
        c.financing.requested_mortgage.purpose.clear();
        c.financing.requested_mortgage.amount = NumericRange::default();
        c.financing.requested_mortgage.ltv = NumericRange::default();
        let mut d = deal();
        d.gds = None;
        let score = match_criterion(&c, &d);
        // credit_score, income_yearly, tds matched = 3; gds missing = 0.5 => 3.5 / 4
        assert!((score - 0.875).abs() < 1e-9, "expected 0.875 got {score}");
    }

    #[test]
    fn a_wrong_environment_yields_no_match() {
        let mut d = deal();
        d.environment = Some("ca_demo".into());
        assert_eq!(match_criterion(&criterion(), &d), -1.0);
    }

    #[test]
    fn an_empty_criterion_never_matches() {
        let empty = CriterionView {
            applicant: CriterionApplicant::default(),
            property: CriterionProperty::default(),
            financing: CriterionFinancing::default(),
            ..criterion()
        };
        assert_eq!(match_criterion(&empty, &deal()), -1.0);
    }

    #[test]
    fn a_malformed_range_is_refused() {
        let body = CriterionBody {
            lender_id: Uuid::new_v4(),
            name: "Bad".into(),
            active: None,
            applicant: Some(CriterionApplicant {
                credit_score: NumericRange { min: Some(800.0), max: Some(600.0) },
                ..Default::default()
            }),
            property: None,
            financing: None,
            platform: None,
        };
        assert!(validate_criterion(&body).is_err());
    }

    /// A partial nested block deserializes, so validation can answer 400.
    ///
    /// The OpenAPI schema declares `CriterionApplicant` (and every other
    /// criterion block) with no required fields: an omitted member means "not
    /// constrained". The structs carried no `#[serde(default)]`, so a caller
    /// bounding one dimension - the shape `applicant: { credit_score: {...} }`
    /// - failed deserialization with 422 before `validate_criterion` could
    /// answer 400 for the malformed range it was actually testing.
    #[test]
    fn a_partial_block_deserializes_so_validation_can_answer_400() {
        let lender_id = Uuid::new_v4();
        let raw = serde_json::json!({
            "lender_id": lender_id,
            "name": "Partial",
            "applicant": { "credit_score": { "min": 800, "max": 700 } }
        });
        let body: CriterionBody = serde_json::from_value(raw)
            .expect("a partial applicant block must deserialize");
        assert_eq!(body.applicant.as_ref().unwrap().credit_score.min, Some(800.0));
        assert!(body.applicant.as_ref().unwrap().residency_status.is_empty());
        // The malformed range is then refused by validation (400), not by the
        // deserializer (422).
        assert!(validate_criterion(&body).is_err());
    }

    /// A match body carrying only the contract's required trio deserializes.
    ///
    /// The published OpenAPI schema lists `mortgage_id`, `amount` and `ltv` as
    /// required (`MatchBody`'s `Option` fields are optional by serde default);
    /// a bare `Vec<String>` is NOT, so `property_features` being absent failed
    /// deserialization with 422 instead of reaching the matcher.
    #[test]
    fn match_body_accepts_the_required_trio_only() {
        let mortgage_id = Uuid::new_v4();
        let raw = serde_json::json!({
            "mortgage_id": mortgage_id,
            "amount": 400_000.0,
            "ltv": 75.0,
        });
        let body: MatchBody = serde_json::from_value(raw)
            .expect("the required trio must deserialize");
        assert!(body.property_features.is_empty());
        assert_eq!(body.mortgage_id, mortgage_id);
    }
}
