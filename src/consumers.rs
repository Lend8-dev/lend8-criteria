// SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
// SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
// SPDX-FileCopyrightText: Copyright Contributors to the Lend8:Criteria
// SPDX-License-Identifier: Apache-2.0

//! Sentin8:Bus consumer for `lend8:criteria` - reacts to the cross-service
//! events this service consumes.
//!
//! Consumes `lend8:mortgages:mortgage:posted` and runs the criteria match
//! against the active criteria rows.
//!
//! Subscribes to the `lend8` stream family over SSE, dispatches each message
//! to the handler below, ACKs on success and reconnects with backoff.

use std::time::Duration;

use futures_util::StreamExt;
use sqlx::PgPool;

/// Consumer group - stable per replica set.
const CONSUMER_GROUP: &str = "lend8:criteria:events";

const RECONNECT_DELAY: Duration = Duration::from_secs(2);

/// Spawn the consumer. Never blocks boot: the router must bind first.
pub fn spawn(pool: PgPool, bus_client: sentin8::bus::client::BusClient) {
    tokio::spawn(async move {
        run(pool, bus_client).await;
    });
}

async fn run(pool: PgPool, bus_client: sentin8::bus::client::BusClient) {
    tracing::info!("criteria: bus consumer started (group={CONSUMER_GROUP})");
    loop {
        match bus_client.sse_consume("lend8", CONSUMER_GROUP).await {
            Ok(resp) => {
                tracing::info!("criteria: SSE connected to 'lend8'");
                sse_loop(&pool, &bus_client, resp).await;
                tracing::info!("criteria: SSE disconnected - reconnecting");
            }
            Err(e) => {
                tracing::warn!(error = %e, "criteria: SSE consume failed");
            }
        }
        tokio::time::sleep(RECONNECT_DELAY).await;
    }
}

async fn sse_loop(
    pool: &PgPool,
    bus_client: &sentin8::bus::client::BusClient,
    resp: reqwest::Response,
) {
    let mut stream = resp.bytes_stream();
    let mut buffer = String::new();
    while let Some(chunk) = stream.next().await {
        let chunk = match chunk {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!(error = %e, "criteria: SSE stream error");
                return;
            }
        };
        buffer.push_str(&String::from_utf8_lossy(&chunk));
        while let Some(blank) = buffer.find("\n\n") {
            let event = buffer[..blank].to_string();
            buffer.drain(..blank + 2);
            let data = event
                .lines()
                .filter_map(|l| l.strip_prefix("data:").map(|s| s.trim_start()))
                .collect::<Vec<_>>()
                .join("");
            if data.is_empty() {
                continue;
            }
            let msg: sentin8::bus::contracts::Message = match serde_json::from_str(&data) {
                Ok(m) => m,
                Err(e) => {
                    tracing::warn!(error = %e, "criteria: unparseable message");
                    continue;
                }
            };
            dispatch(pool, &msg).await;
            if let Err(e) = bus_client.ack("lend8", CONSUMER_GROUP, &msg.message_id).await {
                tracing::warn!(error = %e, message_id = %msg.message_id, "criteria: ack failed");
            }
        }
    }
}

/// Dispatch one consumed message.
pub async fn dispatch(pool: &PgPool, msg: &sentin8::bus::contracts::Message) {
    let env_id = match uuid::Uuid::parse_str(&msg.env_id) {
        Ok(id) => id,
        Err(_) => return,
    };
    if msg.event_type != "lend8:mortgages:mortgage:posted" {
        return;
    }
    let Some(body) = match_body_from_event(&msg.payload) else {
        return;
    };
    if let Err(e) = crate::criteria_store::record_match(pool, env_id, &body).await {
        tracing::warn!(error = %e, "criteria: match on mortgage posted failed");
    }
}

/// Build a match body from a `lend8:mortgages:mortgage:posted` payload.
pub fn match_body_from_event(payload: &serde_json::Value) -> Option<crate::handlers::MatchBody> {
    let applicant = payload.get("applicant");
    let property = payload.get("property");
    let financing = payload.get("financing");
    let requested = financing.and_then(|f| f.get("requested_mortgage")).or(financing);
    // The requested-mortgage block is authoritative, but the posted payload
    // also carries the deal's amount and LTV at the top level. Falling back
    // to those keeps a posted deal matchable when the deal was created with
    // the flat fields and no financing block.
    let number = |v: Option<&serde_json::Value>, key: &str| -> Option<f64> {
        v.and_then(|x| x.get(key)).and_then(|x| x.as_f64())
    };
    let amount = number(requested, "amount")
        .or_else(|| number(Some(payload), "amount"))
        .unwrap_or(0.0);
    let ltv = number(requested, "ltv")
        .or_else(|| number(Some(payload), "ltv"))
        .unwrap_or(0.0);
    let mortgage_id = payload
        .get("mortgage_id")
        .and_then(|v| v.as_str())
        .and_then(|s| uuid::Uuid::parse_str(s).ok())?;
    if amount <= 0.0 || !(0.0..=100.0).contains(&ltv) {
        return None;
    }
    let num = |v: &serde_json::Value, key: &str| v.get(key).and_then(|x| x.as_f64());
    let text = |v: &serde_json::Value, key: &str| {
        v.get(key)
            .and_then(|x| x.as_str())
            .map(|s| s.to_string())
    };
    Some(crate::handlers::MatchBody {
        mortgage_id,
        credit_score: applicant.and_then(|a| num(a, "credit_score")),
        income_yearly: applicant.and_then(|a| num(a, "income_yearly")),
        gds: applicant.and_then(|a| num(a, "gds")),
        tds: applicant.and_then(|a| num(a, "tds")),
        residency_status: applicant.and_then(|a| text(a, "residency_status")),
        income_type: applicant.and_then(|a| text(a, "income_type")),
        property_value: property.and_then(|p| num(p, "value")),
        property_type: property.and_then(|p| text(p, "type")),
        property_usage: property.and_then(|p| text(p, "property_usage")),
        property_features: property
            .and_then(|p| p.get("features"))
            .and_then(|f| f.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default(),
        living_space: property.and_then(|p| num(p, "living_space")),
        lot_size: property.and_then(|p| num(p, "lot_size")),
        amount,
        ltv,
        purpose: requested.and_then(|r| text(r, "purpose")),
        mortgage_charge: requested.and_then(|r| text(r, "mortgage_charge")),
        mortgage_charge_type: requested.and_then(|r| text(r, "mortgage_charge_type")),
        collateral_charge: requested
            .and_then(|r| r.get("collateral_charge"))
            .and_then(|v| v.as_bool()),
        environment: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_posted_payload_builds_a_match_body() {
        let payload = serde_json::json!({
            "mortgage_id": "00000000-0000-0000-0000-000000000010",
            "applicant": {
                "credit_score": 720.0,
                "income_yearly": 120000.0,
                "residency_status": "Citizen",
                "income_type": "Salary"
            },
            "property": { "value": 625000.0, "type": "Detached" },
            "financing": { "requested_mortgage": { "amount": 500000.0, "ltv": 80.0, "purpose": "Purchase" } }
        });
        let body = match_body_from_event(&payload).expect("body");
        assert_eq!(body.amount, 500_000.0);
        assert_eq!(body.ltv, 80.0);
        assert_eq!(body.property_type.as_deref(), Some("Detached"));
        assert_eq!(body.purpose.as_deref(), Some("Purchase"));
    }

    #[test]
    fn a_payload_without_an_amount_is_ignored() {
        let payload = serde_json::json!({ "mortgage_id": "00000000-0000-0000-0000-000000000010" });
        assert!(match_body_from_event(&payload).is_none());
    }

    #[test]
    fn a_flat_payload_without_a_financing_block_still_matches() {
        let payload = serde_json::json!({
            "mortgage_id": "00000000-0000-0000-0000-000000000010",
            "amount": 480000.0,
            "ltv": 75.0,
            "property": { "value": 640000.0, "type": "Detached" }
        });
        let body = match_body_from_event(&payload).expect("body");
        assert_eq!(body.amount, 480_000.0);
        assert_eq!(body.ltv, 75.0);
        assert_eq!(body.property_type.as_deref(), Some("Detached"));
    }
}
