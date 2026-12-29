// SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
// SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
// SPDX-FileCopyrightText: Copyright Contributors to the Lend8:Criteria
// SPDX-License-Identifier: Apache-2.0

//! Lend8:Criteria operator surface - SDUI page and data definitions
//! (`DESIGN.md` §4).

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use sentin8::sdui::page::{AdminPage, AdminUiPage};
use sentin8::sdui::response::AdminUiResponse;
use sentin8::sdui::widget::{
    FormFieldType, FormMethod, SduiWidget, TextAlign, WidgetCard, WidgetDataTable,
    WidgetDataTableColumn, WidgetForm, WidgetFormField, WidgetText, WidgetTextType,
};
use sqlx::Row;
use uuid::Uuid;

use crate::handlers::AppState;

/// Scopes that may open the criteria operator surface.
const READ_SCOPES: &[&str] = &[
    "lend8:criteria:criteria:read",
    "lend8:criteria:criteria:write",
];

/// Authorize any one of the given Shield actions after identity verification.
async fn authorize_any(
    state: &AppState,
    headers: &HeaderMap,
    actions: &[&str],
) -> Result<crate::auth::AuthContext, (StatusCode, String)> {
    let a = crate::auth::verify(&state.workload_registry, &state.config, headers).await?;
    let mut last = None;
    for action in actions {
        match crate::policy::require(
            &state.policy,
            &a,
            headers,
            sentin8::shield::EvalTarget::new(*action),
        )
        .await
        {
            Ok(_) => return Ok(a),
            Err(error) => last = Some(error),
        }
    }
    Err(last.unwrap_or((
        StatusCode::FORBIDDEN,
        "missing a lend8:criteria read scope".into(),
    )))
}

fn db_err() -> (StatusCode, String) {
    (StatusCode::INTERNAL_SERVER_ERROR, "database error".into())
}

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

fn text_value(value: &serde_json::Value) -> Option<String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn float_value(value: &serde_json::Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
}

fn bool_value(value: &serde_json::Value) -> Option<bool> {
    value.as_bool().or_else(|| {
        value
            .as_str()
            .map(|s| matches!(s.trim().to_ascii_lowercase().as_str(), "true" | "1" | "yes"))
    })
}

fn col(key: &str, label: &str, sortable: bool) -> WidgetDataTableColumn {
    WidgetDataTableColumn {
        key: key.into(),
        label: label.into(),
        sortable,
        width: None,
        format: None,
    }
}

fn table(columns: Vec<WidgetDataTableColumn>, endpoint: &str, empty: &str) -> SduiWidget {
    SduiWidget::DataTable(WidgetDataTable {
        columns,
        data_endpoint: endpoint.into(),
        sortable: true,
        filterable: true,
        page_size: 50,
        empty_message: Some(empty.into()),
        row_link: None,
        row_actions: vec![],
    })
}

fn card(title: &str, body: &str) -> SduiWidget {
    SduiWidget::Card(WidgetCard {
        title: Some(title.into()),
        subtitle: None,
        children: vec![SduiWidget::Text(WidgetText {
            text: body.into(),
            text_type: WidgetTextType::Body,
            align: TextAlign::Left,
            max_lines: None,
        })],
        actions: vec![],
    })
}

fn form_field(
    key: &str,
    label: &str,
    field_type: FormFieldType,
    required: bool,
    placeholder: Option<&str>,
    help_text: Option<&str>,
) -> WidgetFormField {
    WidgetFormField {
        key: key.into(),
        label: label.into(),
        field_type,
        required,
        placeholder: placeholder.map(Into::into),
        default_value: None,
        options: None,
        validation: None,
        width: None,
        help_text: help_text.map(Into::into),
        visible_if: None,
    }
}

/// Resolve one admin page definition, or `None` for an unknown route.
pub fn page_definition(page: &str) -> Option<AdminUiPage> {
    match page {
        "overview" => Some(
            AdminPage::new("Criteria Overview")
                .widget(card(
                    "Lender criteria",
                    "Lend8:Criteria keeps each lender's lending box: inclusive applicant, \
                 property and financing range boxes. A posted deal is matched against every \
                 active criterion; an empty range is unconstrained.",
                ))
                .widget(table(
                    vec![col("metric", "Metric", true), col("value", "Value", true)],
                    "/overview",
                    "No criteria activity yet.",
                ))
                .build(),
        ),
        "criteria" => Some(
            AdminPage::new("Criteria")
                .widget(card(
                    "Lending boxes",
                    "A criterion carries the lender identifier, display name and active flag \
                 along with its range boxes. A repeat with the same lender and name updates \
                 the criterion.",
                ))
                .widget(table(
                    vec![
                        col("name", "Name", true),
                        col("active", "Active", true),
                        col("credit_score_min", "Min score", true),
                        col("ltv_max", "Max LTV", true),
                        col("amount_max", "Max amount", true),
                    ],
                    "/criteria",
                    "No criteria recorded yet.",
                ))
                .build(),
        ),
        "criteria/new" => Some(
            AdminPage::new("New Criterion")
                .widget(card(
                    "Criterion entry",
                    "Create a lender criterion. Each range takes an optional minimum and \
                 maximum; min must not exceed max. An empty range is unconstrained and \
                 matches no dimension in the score.",
                ))
                .widget(SduiWidget::Form(WidgetForm {
                    fields: vec![
                        form_field(
                            "lender_id",
                            "Lender identifier",
                            FormFieldType::Text,
                            true,
                            Some("00000000-0000-0000-0000-000000000003"),
                            None,
                        ),
                        form_field(
                            "name",
                            "Name",
                            FormFieldType::Text,
                            true,
                            Some("Prime five-year"),
                            None,
                        ),
                        form_field(
                            "credit_score_min",
                            "Minimum credit score",
                            FormFieldType::Decimal,
                            false,
                            Some("680"),
                            None,
                        ),
                        form_field(
                            "credit_score_max",
                            "Maximum credit score",
                            FormFieldType::Decimal,
                            false,
                            Some("900"),
                            None,
                        ),
                        form_field(
                            "income_yearly_min",
                            "Minimum yearly income",
                            FormFieldType::Decimal,
                            false,
                            Some("60000"),
                            None,
                        ),
                        form_field(
                            "ltv_max",
                            "Maximum LTV",
                            FormFieldType::Decimal,
                            false,
                            Some("80"),
                            None,
                        ),
                        form_field(
                            "amount_max",
                            "Maximum amount",
                            FormFieldType::Decimal,
                            false,
                            Some("1000000"),
                            None,
                        ),
                        form_field(
                            "property_types",
                            "Property types",
                            FormFieldType::Text,
                            false,
                            Some("detached,semi_detached"),
                            Some("Comma-separated; empty means unconstrained"),
                        ),
                        form_field(
                            "purposes",
                            "Purposes",
                            FormFieldType::Text,
                            false,
                            Some("purchase"),
                            Some("Comma-separated; empty means unconstrained"),
                        ),
                    ],
                    submit_endpoint: "/v1/admin/criteria".into(),
                    submit_label: "Save criterion".into(),
                    cancel_label: "Cancel".into(),
                    method: FormMethod::Post,
                }))
                .build(),
        ),
        "settings" => Some(
            AdminPage::new("Criteria Settings")
                .widget(card(
                    "Criteria posture",
                    "Every range bound is inclusive. A criterion with no constrained dimension \
                 matches zero dimensions and is never returned by the match route.",
                ))
                .widget(table(
                    vec![col("key", "Setting", true), col("value", "Value", false)],
                    "/settings",
                    "No settings.",
                ))
                .build(),
        ),
        _ => None,
    }
}

/// `GET /v1/admin/ui/{page}` - SDUI page definitions for the criteria surface.
///
/// # Errors
/// Returns `403` when the caller holds no criteria read scope and `404` for an
/// unknown page route.
#[utoipa::path(
    get,
    path = "/v1/admin/ui/{page}",
    params(("page" = String, Path, description = "Admin UI page route")),
    responses(
        (status = 200, description = "SDUI page definition", body = sentin8::sdui::AdminUiResponse),
        (status = 403, description = "Caller lacks a lend8:criteria read scope"),
        (status = 404, description = "Unknown page")
    ),
    security(("lend8:criteria:criteria:read" = [])),
    tag = "admin-ui"
)]
pub async fn get_admin_ui(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(page): Path<String>,
) -> Result<Json<AdminUiResponse>, (StatusCode, String)> {
    let _ = authorize_any(&state, &headers, READ_SCOPES).await?;
    let Some(def) = page_definition(&page) else {
        return Err((
            StatusCode::NOT_FOUND,
            format!("Unknown admin UI page: {page}"),
        ));
    };
    Ok(Json(AdminUiResponse::page(def)))
}

/// `GET /v1/admin/overview` - the criteria counters.
#[utoipa::path(
    get,
    path = "/v1/admin/overview",
    responses(
        (status = 200, description = "Overview metrics"),
        (status = 403, description = "Caller lacks a lend8:criteria read scope")
    ),
    security(("lend8:criteria:criteria:read" = [])),
    tag = "admin-ui"
)]
pub async fn admin_overview(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let a = authorize_any(&state, &headers, READ_SCOPES).await?;
    let env_id = a.env_id();
    let mut conn = state.pool.begin().await.map_err(|_| db_err())?;
    set_tenant_context(&mut conn, env_id)
        .await
        .map_err(|_| db_err())?;
    let metrics: Vec<(&str, &str)> = vec![
        (
            "Criteria",
            "SELECT count(*)::BIGINT FROM criteria.criteria WHERE env_id = $1",
        ),
        (
            "Active criteria",
            "SELECT count(*)::BIGINT FROM criteria.criteria WHERE env_id = $1 AND active = true",
        ),
        (
            "Matches recorded",
            "SELECT count(*)::BIGINT FROM criteria.criteria_matches WHERE env_id = $1",
        ),
        (
            "Lenders with criteria",
            "SELECT count(DISTINCT lender_id)::BIGINT FROM criteria.criteria WHERE env_id = $1",
        ),
    ];
    let mut rows = Vec::with_capacity(metrics.len());
    for (metric, sql) in metrics {
        let value: i64 = sqlx::query_scalar(sql)
            .bind(env_id)
            .fetch_one(&mut *conn)
            .await
            .map_err(|_| db_err())?;
        rows.push(serde_json::json!({ "id": metric, "metric": metric, "value": value }));
    }
    conn.commit().await.map_err(|_| db_err())?;
    Ok(Json(serde_json::Value::Array(rows)))
}

/// `GET /v1/admin/criteria` - the criterion rows.
#[utoipa::path(
    get,
    path = "/v1/admin/criteria",
    responses(
        (status = 200, description = "Criteria"),
        (status = 403, description = "Caller lacks a lend8:criteria read scope")
    ),
    security(("lend8:criteria:criteria:read" = [])),
    tag = "admin-ui"
)]
pub async fn admin_criteria(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let a = authorize_any(&state, &headers, READ_SCOPES).await?;
    let env_id = a.env_id();
    let mut conn = state.pool.begin().await.map_err(|_| db_err())?;
    set_tenant_context(&mut conn, env_id)
        .await
        .map_err(|_| db_err())?;
    let rows = sqlx::query(
        "SELECT id, lender_id, name, active, credit_score_min, ltv_max, amount_max \
         FROM criteria.criteria WHERE env_id = $1 ORDER BY updated_at DESC LIMIT 200",
    )
    .bind(env_id)
    .fetch_all(&mut *conn)
    .await
    .map_err(|_| db_err())?;
    conn.commit().await.map_err(|_| db_err())?;
    let out: Vec<serde_json::Value> = rows
        .iter()
        .map(|row| {
            let id: Uuid = row.get("id");
            let lender_id: Uuid = row.get("lender_id");
            serde_json::json!({
                "id": id.to_string(),
                "lender_id": lender_id.to_string(),
                "name": row.get::<String, _>("name"),
                "active": row.get::<bool, _>("active"),
                "credit_score_min": row.get::<Option<f64>, _>("credit_score_min"),
                "ltv_max": row.get::<Option<f64>, _>("ltv_max"),
                "amount_max": row.get::<Option<f64>, _>("amount_max"),
            })
        })
        .collect();
    Ok(Json(serde_json::Value::Array(out)))
}

/// `POST /v1/admin/criteria` - save a criterion from the SDUI form.
#[utoipa::path(
    post,
    path = "/v1/admin/criteria",
    request_body = serde_json::Value,
    responses(
        (status = 200, description = "Redirect to criteria"),
        (status = 400, description = "Invalid form input"),
        (status = 403, description = "Caller lacks lend8:criteria:criteria:write")
    ),
    security(("lend8:criteria:criteria:write" = [])),
    tag = "admin-ui"
)]
pub async fn admin_create_criterion(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<AdminUiResponse>, (StatusCode, String)> {
    let _ = authorize_any(&state, &headers, &["lend8:criteria:criteria:write"]).await?;
    let lender_raw = text_value(&body["lender_id"])
        .ok_or_else(|| (StatusCode::BAD_REQUEST, "lender_id is required".to_string()))?;
    let lender_id = Uuid::parse_str(&lender_raw)
        .map_err(|_| (StatusCode::BAD_REQUEST, "lender_id must be a UUID".to_string()))?;
    let list_value = |key: &str| -> Option<Vec<String>> {
        text_value(&body[key]).map(|raw| {
            raw.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
    };
    let request = crate::handlers::CriterionBody {
        lender_id,
        name: text_value(&body["name"])
            .ok_or_else(|| (StatusCode::BAD_REQUEST, "name is required".to_string()))?,
        active: bool_value(&body["active"]),
        credit_score_min: float_value(&body["credit_score_min"]),
        credit_score_max: float_value(&body["credit_score_max"]),
        income_yearly_min: float_value(&body["income_yearly_min"]),
        income_yearly_max: float_value(&body["income_yearly_max"]),
        gds_min: float_value(&body["gds_min"]),
        gds_max: float_value(&body["gds_max"]),
        tds_min: float_value(&body["tds_min"]),
        tds_max: float_value(&body["tds_max"]),
        property_value_min: float_value(&body["property_value_min"]),
        property_value_max: float_value(&body["property_value_max"]),
        amount_min: float_value(&body["amount_min"]),
        amount_max: float_value(&body["amount_max"]),
        ltv_min: float_value(&body["ltv_min"]),
        ltv_max: float_value(&body["ltv_max"]),
        property_types: list_value("property_types"),
        purposes: list_value("purposes"),
    };
    let _ = crate::handlers::save_criterion(State(state), headers, Json(request)).await?;
    Ok(Json(AdminUiResponse::redirect("criteria")))
}

/// `GET /v1/admin/settings` - the criteria posture rows.
#[utoipa::path(
    get,
    path = "/v1/admin/settings",
    responses(
        (status = 200, description = "Settings"),
        (status = 403, description = "Caller lacks a lend8:criteria read scope")
    ),
    security(("lend8:criteria:criteria:read" = [])),
    tag = "admin-ui"
)]
pub async fn admin_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let a = authorize_any(&state, &headers, READ_SCOPES).await?;
    let rows = vec![
        serde_json::json!({
            "id": "environment",
            "key": "Environment",
            "value": a.env_id().to_string(),
        }),
        serde_json::json!({
            "id": "ranges",
            "key": "Range bounds",
            "value": "inclusive on both bounds; an empty range is unconstrained",
        }),
        serde_json::json!({
            "id": "scoring",
            "key": "Match score",
            "value": "number of satisfied non-empty dimensions; zero means no match",
        }),
    ];
    Ok(Json(serde_json::Value::Array(rows)))
}
