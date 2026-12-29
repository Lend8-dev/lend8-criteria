<!--
SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
SPDX-FileCopyrightText: Copyright Contributors to the Lend8:Criteria
SPDX-License-Identifier: Apache-2.0
-->

# Lend8:Criteria - Detailed Design Document

## 1. Scope & Context

The service owns the `criteria` schema of the `lend8` database and the
`lend8:criteria` service identity. It owns no platform infrastructure and no
other service's tables.

```mermaid
graph TD
    Caller -->|"user token via BFF"| Svc[Lend8:Criteria]
    Svc -->|"FORCE RLS / criteria schema"| PG[(lend8 database)]
    Svc -->|"outbox / POST /v1/produce"| Bus[Sentin8:Bus]
    Svc -->|"POST /v1/audit"| Sys[Sentin8:Sys]
    Svc -->|"verify token"| Auth[Sentin8:Auth]
    Svc -->|"step-5 policy"| Shield[Shield]
```

## 2. Runtime Architecture

- Listen port from `LEND8_CRITERIA_PORT`; DSN from
  `LEND8_CRITERIA_DATABASE_URL`.
- Boots on the platform `sentin8::shell`.
- Every mutating handler opens a transaction, sets the tenant context, writes
  the domain row, writes the outbox row and writes the audit event, then
  commits.

## 3. Data Model

`criteria.criteria` is keyed by `(env_id, id)` and unique on `(env_id, lender_id, name)`;
the CHECK constraints pin `min <= max` for every range. `criteria.criteria_matches`
records one scored match per `(env_id, mortgage_id, criterion_id)`.

Every table enables and forces row-level security on `env_id`; the handler
sets `sentin8_set_tenant_context($1)` on the transaction before the first
query.

## 4. API Surface

| Route | Purpose | Scope |
|---|---|---|
| `POST /v1/criteria` | Save or update a criterion | `lend8:criteria:criteria:write` |
| `GET /v1/criteria` | List criteria (lender, active filters) | `lend8:criteria:criteria:read` |
| `GET /v1/criteria/{id}` | Read one criterion | `lend8:criteria:criteria:read` |
| `POST /v1/criteria/match` | Match a deal against the active criteria | `lend8:criteria:criteria:write` |

### Operator surface (SDUI)

| Page | Purpose |
|---|---|
| `overview` |
| `criteria` |
| `criteria/new` |
| `settings` |

Each page is served at `GET /v1/admin/ui/{page}`; its data endpoint is served
at `/v1/admin{endpoint}` and its form submit at `/v1/admin/{resource}`.

### Emitted events

| Event | Fires when |
|---|---|
| `lend8:criteria:criterion:saved` | A criterion is saved or changed |
| `lend8:criteria:match:recorded` | A posted deal has been scored against the active criteria |

## 5. Cross-Cutting Concerns

### Authentication

Every handler verifies the bearer token (or resolves a certificate workload
identity for M2M) then evaluates the Shield policy action for the resource. A
missing scope is `403`; a missing or invalid token is `401`.

### Tenant isolation

Every table enables and forces row-level security on `env_id`; the handler
sets the tenant context and binds `env_id` explicitly in every statement.

### Audit

Every mutating handler writes an audit event in the same transaction. The
shell pushes pending journal rows to `Sentin8:Sys` and retries on failure.

### Health and readiness

`/v1/health` returns status, service name, version and build hash.

## 6. Failure Modes & Recovery

| Situation | Behavior |
|---|---|
| Bus outage | Outbox rows persist and relay retries; no event is lost |
| Sys audit outage | Journal rows persist and the push loop retries |
| Database outage | Handler returns 500; no partial write survives the transaction |

## 7. Concurrency & Performance Model

- Reads are bounded (`LIMIT 200`) and indexed on the entity key.
- Mutating writes lock the target row (`FOR UPDATE`) where a transition is
  checked before it is applied.

## 8. Invariants, Insecure-Defaults Rejected, Unsafe Rationale

- Every range bound is inclusive on both bounds; an empty range is unconstrained.
- A criterion range must have `min <= max`; a malformed range is refused with `400`.
- A criterion with no constrained dimension matches zero dimensions and is never returned by the match route.
- The match score is the number of satisfied non-empty dimensions; a failed constrained dimension zeroes the score.
- A missing deal value fails a constrained dimension; an unconstrained dimension is skipped.
- The match writes a `criteria_matches` row per matched criterion and one `lend8:criteria:match:recorded` event in the same transaction.

## 9. Testing Strategy

- Unit tests pin the validation and rule set.
- Contract tests pin the SDUI surface and the OpenAPI document.
- The end-to-end suite drives the browser through the BFF proxy only.

## 10. Open Questions

- The provider integration for the related external account stays an operator
  choice resolved by credential reference.
