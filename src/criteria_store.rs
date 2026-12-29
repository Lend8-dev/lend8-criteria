// SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
// SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
// SPDX-FileCopyrightText: Copyright Contributors to the Lend8:Criteria
// SPDX-License-Identifier: Apache-2.0

//! Criteria match persistence - the shared path the HTTP match route and the
//! Bus consumer both call (`DESIGN.md` §4).

use sqlx::Row;
use uuid::Uuid;

use crate::handlers::{match_criterion, MatchBody, MatchResultView};

/// Run the match against every active criterion and record the results.
///
/// The match rows and the `lend8:criteria:match:recorded` event are written
/// in one transaction. Returns the matched criteria.
pub async fn record_match(
    pool: &sqlx::PgPool,
    env_id: Uuid,
    body: &MatchBody,
) -> Result<Vec<MatchResultView>, sqlx::Error> {
    let mut conn = pool.begin().await?;
    sqlx::query("SELECT sentin8_set_tenant_context($1)")
        .bind(env_id)
        .execute(&mut *conn)
        .await?;
    let rows = sqlx::query(
        "SELECT id, lender_id, name, active, applicant, property, financing, platform \
         FROM criteria.criteria WHERE env_id = $1 AND active = true ORDER BY name LIMIT 500",
    )
    .bind(env_id)
    .fetch_all(&mut *conn)
    .await?;

    let mut results: Vec<MatchResultView> = Vec::new();
    for row in rows {
        let criterion = row_to_criterion(row);
        let raw = match_criterion(&criterion, body);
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
        .bind(env_id)
        .bind(body.mortgage_id)
        .bind(criterion.id)
        .bind(score)
        .execute(&mut *conn)
        .await?;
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
    let _ = sentin8::bus::outbox::insert_outbox_row(
        &mut *conn,
        env_id,
        "criteria",
        "lend8:criteria:match:recorded",
        &payload,
    )
    .await;

    conn.commit().await?;
    Ok(results)
}

/// Map a criterion row into its wire view.
fn row_to_criterion(row: sqlx::postgres::PgRow) -> crate::handlers::CriterionView {
    let applicant: serde_json::Value = row.get("applicant");
    let property: serde_json::Value = row.get("property");
    let financing: serde_json::Value = row.get("financing");
    let platform: serde_json::Value = row.get("platform");
    crate::handlers::CriterionView {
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
