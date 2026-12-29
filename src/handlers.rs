// SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
// SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
// SPDX-FileCopyrightText: Copyright Contributors to the Lend8:Criteria
// SPDX-License-Identifier: Apache-2.0

//! Lend8:Criteria HTTP handlers - lender criteria boxes and the deal match
//! (`DESIGN.md` §4).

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
    /// Minimum applicant credit score.
    pub credit_score_min: Option<f64>,
    /// Maximum applicant credit score.
    pub credit_score_max: Option<f64>,
    /// Minimum applicant yearly income.
    pub income_yearly_min: Option<f64>,
    /// Maximum applicant yearly income.
    pub income_yearly_max: Option<f64>,
    /// Minimum GDS ratio.
    pub gds_min: Option<f64>,
    /// Maximum GDS ratio.
    pub gds_max: Option<f64>,
    /// Minimum TDS ratio.
    pub tds_min: Option<f64>,
    /// Maximum TDS ratio.
    pub tds_max: Option<f64>,
    /// Minimum property value.
    pub property_value_min: Option<f64>,
    /// Maximum property value.
    pub property_value_max: Option<f64>,
    /// Minimum requested amount.
    pub amount_min: Option<f64>,
    /// Maximum requested amount.
    pub amount_max: Option<f64>,
    /// Minimum loan-to-value ratio.
    pub ltv_min: Option<f64>,
    /// Maximum loan-to-value ratio.
    pub ltv_max: Option<f64>,
    /// Allowed property types; empty means unconstrained.
    pub property_types: Vec<String>,
    /// Allowed purposes; empty means unconstrained.
    pub purposes: Vec<String>,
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
    /// Minimum applicant credit score.
    pub credit_score_min: Option<f64>,
    /// Maximum applicant credit score.
    pub credit_score_max: Option<f64>,
    /// Minimum applicant yearly income.
    pub income_yearly_min: Option<f64>,
    /// Maximum applicant yearly income.
    pub income_yearly_max: Option<f64>,
    /// Minimum GDS ratio.
    pub gds_min: Option<f64>,
    /// Maximum GDS ratio.
    pub gds_max: Option<f64>,
    /// Minimum TDS ratio.
    pub tds_min: Option<f64>,
    /// Maximum TDS ratio.
    pub tds_max: Option<f64>,
    /// Minimum property value.
    pub property_value_min: Option<f64>,
    /// Maximum property value.
    pub property_value_max: Option<f64>,
    /// Minimum requested amount.
    pub amount_min: Option<f64>,
    /// Maximum requested amount.
    pub amount_max: Option<f64>,
    /// Minimum loan-to-value ratio.
    pub ltv_min: Option<f64>,
    /// Maximum loan-to-value ratio.
    pub ltv_max: Option<f64>,
    /// Allowed property types; empty means unconstrained.
    pub property_types: Option<Vec<String>>,
    /// Allowed purposes; empty means unconstrained.
    pub purposes: Option<Vec<String>>,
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
    /// Property value.
    pub property_value: Option<f64>,
    /// Requested mortgage amount.
    pub amount: f64,
    /// Requested loan-to-value ratio.
    pub ltv: f64,
    /// Property type.
    pub property_type: Option<String>,
    /// Loan purpose.
    pub purpose: Option<String>,
}

/// A match result: one criterion that matched a deal.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct MatchResultView {
    /// Criterion identifier.
    pub criterion_id: Uuid,
    /// Number of satisfied non-empty dimensions.
    pub score: i32,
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

/// A numeric range with optional inclusive bounds.
#[derive(Debug, Clone, Copy)]
pub struct Range {
    /// Lower bound, inclusive.
    pub min: Option<f64>,
    /// Upper bound, inclusive.
    pub max: Option<f64>,
}

impl Range {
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
}

/// Evaluate one criterion against a deal summary.
///
/// Returns the number of satisfied non-empty dimensions, or `0` when any
/// constrained dimension fails or no dimension is constrained at all. A
/// criterion with no filters matches zero dimensions and is never returned.
pub fn match_score(criterion: &CriterionView, deal: &MatchBody) -> i32 {
    let mut score = 0i32;
    let mut checked = 0i32;

    let mut check = |range: Range, value: Option<f64>| -> bool {
        if range.is_empty() {
            return true;
        }
        checked += 1;
        match value {
            Some(v) => {
                if range.contains(v) {
                    score += 1;
                    true
                } else {
                    false
                }
            }
            None => false,
        }
    };

    if !check(
        Range { min: criterion.credit_score_min, max: criterion.credit_score_max },
        deal.credit_score,
    ) {
        return 0;
    }
    if !check(
        Range { min: criterion.income_yearly_min, max: criterion.income_yearly_max },
        deal.income_yearly,
    ) {
        return 0;
    }
    if !check(Range { min: criterion.gds_min, max: criterion.gds_max }, deal.gds) {
        return 0;
    }
    if !check(Range { min: criterion.tds_min, max: criterion.tds_max }, deal.tds) {
        return 0;
    }
    if !check(
        Range { min: criterion.property_value_min, max: criterion.property_value_max },
        deal.property_value,
    ) {
        return 0;
    }
    if !check(Range { min: criterion.amount_min, max: criterion.amount_max }, Some(deal.amount))
    {
        return 0;
    }
    if !check(Range { min: criterion.ltv_min, max: criterion.ltv_max }, Some(deal.ltv)) {
        return 0;
    }

    if !criterion.property_types.is_empty() {
        checked += 1;
        let ok = deal
            .property_type
            .as_deref()
            .is_some_and(|t| criterion.property_types.iter().any(|p| p == t));
        if !ok {
            return 0;
        }
        score += 1;
    }
    if !criterion.purposes.is_empty() {
        checked += 1;
        let ok = deal
            .purpose
            .as_deref()
            .is_some_and(|p| criterion.purposes.iter().any(|c| c == p));
        if !ok {
            return 0;
        }
        score += 1;
    }

    if checked == 0 {
        return 0;
    }
    score
}

/// Validate a criterion save body.
pub fn validate_criterion(body: &CriterionBody) -> Result<(), String> {
    if body.name.trim().is_empty() {
        return Err("name is required".into());
    }
    let ranges = [
        ("credit_score", body.credit_score_min, body.credit_score_max),
        ("income_yearly", body.income_yearly_min, body.income_yearly_max),
        ("gds", body.gds_min, body.gds_max),
        ("tds", body.tds_min, body.tds_max),
        ("property_value", body.property_value_min, body.property_value_max),
        ("amount", body.amount_min, body.amount_max),
        ("ltv", body.ltv_min, body.ltv_max),
    ];
    for (name, min, max) in ranges {
        let range = Range { min, max };
        if !range.is_well_formed() {
            return Err(format!("{name} range must have min <= max"));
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
    let mut conn = state.pool.begin().await.map_err(err_db)?;
    set_tenant_context(&mut conn, a.env_id())
        .await
        .map_err(err_db)?;
    let row = sqlx::query(
        "INSERT INTO criteria.criteria \
         (id, env_id, lender_id, name, active, credit_score_min, credit_score_max, \
          income_yearly_min, income_yearly_max, gds_min, gds_max, tds_min, tds_max, \
          property_value_min, property_value_max, amount_min, amount_max, ltv_min, ltv_max, \
          property_types, purposes) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, \
                 $18, $19, $20, $21) \
         ON CONFLICT (env_id, lender_id, name) DO UPDATE SET \
           active = EXCLUDED.active, credit_score_min = EXCLUDED.credit_score_min, \
           credit_score_max = EXCLUDED.credit_score_max, \
           income_yearly_min = EXCLUDED.income_yearly_min, \
           income_yearly_max = EXCLUDED.income_yearly_max, \
           gds_min = EXCLUDED.gds_min, gds_max = EXCLUDED.gds_max, \
           tds_min = EXCLUDED.tds_min, tds_max = EXCLUDED.tds_max, \
           property_value_min = EXCLUDED.property_value_min, \
           property_value_max = EXCLUDED.property_value_max, \
           amount_min = EXCLUDED.amount_min, amount_max = EXCLUDED.amount_max, \
           ltv_min = EXCLUDED.ltv_min, ltv_max = EXCLUDED.ltv_max, \
           property_types = EXCLUDED.property_types, purposes = EXCLUDED.purposes, \
           updated_at = now() \
         RETURNING id, lender_id, name, active, credit_score_min, credit_score_max, \
                   income_yearly_min, income_yearly_max, gds_min, gds_max, tds_min, tds_max, \
                   property_value_min, property_value_max, amount_min, amount_max, \
                   ltv_min, ltv_max, property_types, purposes",
    )
    .bind(id)
    .bind(a.env_id())
    .bind(body.lender_id)
    .bind(body.name.trim())
    .bind(body.active.unwrap_or(true))
    .bind(body.credit_score_min)
    .bind(body.credit_score_max)
    .bind(body.income_yearly_min)
    .bind(body.income_yearly_max)
    .bind(body.gds_min)
    .bind(body.gds_max)
    .bind(body.tds_min)
    .bind(body.tds_max)
    .bind(body.property_value_min)
    .bind(body.property_value_max)
    .bind(body.amount_min)
    .bind(body.amount_max)
    .bind(body.ltv_min)
    .bind(body.ltv_max)
    .bind(body.property_types.clone().unwrap_or_default())
    .bind(body.purposes.clone().unwrap_or_default())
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
        "SELECT id, lender_id, name, active, credit_score_min, credit_score_max, \
                income_yearly_min, income_yearly_max, gds_min, gds_max, tds_min, tds_max, \
                property_value_min, property_value_max, amount_min, amount_max, \
                ltv_min, ltv_max, property_types, purposes \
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
        "SELECT id, lender_id, name, active, credit_score_min, credit_score_max, \
                income_yearly_min, income_yearly_max, gds_min, gds_max, tds_min, tds_max, \
                property_value_min, property_value_max, amount_min, amount_max, \
                ltv_min, ltv_max, property_types, purposes \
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
        "SELECT id, lender_id, name, active, credit_score_min, credit_score_max, \
                income_yearly_min, income_yearly_max, gds_min, gds_max, tds_min, tds_max, \
                property_value_min, property_value_max, amount_min, amount_max, \
                ltv_min, ltv_max, property_types, purposes \
         FROM criteria.criteria WHERE env_id = $1 AND active = true ORDER BY name LIMIT 500",
    )
    .bind(a.env_id())
    .fetch_all(&mut *conn)
    .await
    .map_err(err_db)?;

    let mut results: Vec<MatchResultView> = Vec::new();
    for row in rows {
        let criterion = row_to_criterion(row);
        let score = match_score(&criterion, &body);
        if score <= 0 {
            continue;
        }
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
    CriterionView {
        id: row.get("id"),
        lender_id: row.get("lender_id"),
        name: row.get("name"),
        active: row.get("active"),
        credit_score_min: row.get("credit_score_min"),
        credit_score_max: row.get("credit_score_max"),
        income_yearly_min: row.get("income_yearly_min"),
        income_yearly_max: row.get("income_yearly_max"),
        gds_min: row.get("gds_min"),
        gds_max: row.get("gds_max"),
        tds_min: row.get("tds_min"),
        tds_max: row.get("tds_max"),
        property_value_min: row.get("property_value_min"),
        property_value_max: row.get("property_value_max"),
        amount_min: row.get("amount_min"),
        amount_max: row.get("amount_max"),
        ltv_min: row.get("ltv_min"),
        ltv_max: row.get("ltv_max"),
        property_types: row.get("property_types"),
        purposes: row.get("purposes"),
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
            credit_score_min: Some(680.0),
            credit_score_max: Some(900.0),
            income_yearly_min: Some(60_000.0),
            income_yearly_max: None,
            gds_min: None,
            gds_max: Some(40.0),
            tds_min: None,
            tds_max: Some(44.0),
            property_value_min: Some(100_000.0),
            property_value_max: None,
            amount_min: None,
            amount_max: Some(1_000_000.0),
            ltv_min: None,
            ltv_max: Some(80.0),
            property_types: vec!["detached".into()],
            purposes: vec!["purchase".into()],
        }
    }

    fn deal() -> MatchBody {
        MatchBody {
            mortgage_id: Uuid::new_v4(),
            credit_score: Some(720.0),
            income_yearly: Some(120_000.0),
            gds: Some(35.0),
            tds: Some(42.0),
            property_value: Some(600_000.0),
            amount: 480_000.0,
            ltv: 80.0,
            property_type: Some("detached".into()),
            purpose: Some("purchase".into()),
        }
    }

    #[test]
    fn a_matching_deal_scores_every_dimension() {
        let score = match_score(&criterion(), &deal());
        // 7 numeric ranges + 2 enumerated dimensions = 9
        assert_eq!(score, 9);
    }

    #[test]
    fn a_failing_dimension_zeroes_the_score() {
        let mut d = deal();
        d.credit_score = Some(600.0);
        assert_eq!(match_score(&criterion(), &d), 0);
    }

    #[test]
    fn an_absent_deal_value_fails_a_constrained_dimension() {
        let mut d = deal();
        d.gds = None;
        assert_eq!(match_score(&criterion(), &d), 0);
    }

    #[test]
    fn an_empty_criterion_matches_zero_dimensions() {
        let empty = CriterionView {
            credit_score_min: None,
            credit_score_max: None,
            income_yearly_min: None,
            income_yearly_max: None,
            gds_min: None,
            gds_max: None,
            tds_min: None,
            tds_max: None,
            property_value_min: None,
            property_value_max: None,
            amount_min: None,
            amount_max: None,
            ltv_min: None,
            ltv_max: None,
            property_types: vec![],
            purposes: vec![],
            ..criterion()
        };
        assert_eq!(match_score(&empty, &deal()), 0);
    }

    #[test]
    fn range_bounds_are_inclusive() {
        let r = Range { min: Some(1.0), max: Some(5.0) };
        assert!(r.contains(1.0));
        assert!(r.contains(5.0));
        assert!(!r.contains(5.01));
        assert!(Range { min: None, max: None }.is_empty());
    }

    #[test]
    fn a_malformed_range_is_refused() {
        let mut c = CriterionBody {
            lender_id: Uuid::new_v4(),
            name: "Bad".into(),
            active: None,
            credit_score_min: Some(800.0),
            credit_score_max: Some(600.0),
            income_yearly_min: None,
            income_yearly_max: None,
            gds_min: None,
            gds_max: None,
            tds_min: None,
            tds_max: None,
            property_value_min: None,
            property_value_max: None,
            amount_min: None,
            amount_max: None,
            ltv_min: None,
            ltv_max: None,
            property_types: None,
            purposes: None,
        };
        assert!(validate_criterion(&c).is_err());
        c.credit_score_min = Some(600.0);
        assert!(validate_criterion(&c).is_ok());
    }
}
