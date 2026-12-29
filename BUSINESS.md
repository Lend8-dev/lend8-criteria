<!--
SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
SPDX-FileCopyrightText: Copyright Contributors to the Lend8:Criteria
SPDX-License-Identifier: Apache-2.0
-->

# Lend8:Criteria - Business Requirements & Functionality

> Audience: product owners and business analysts. See [architecture](README.md)
> and [detailed design](DESIGN.md).

## 1. Business Purpose

Lender criteria boxes and the deal match.

## 2. Business Scope (What the service Provides)

- Every range bound is inclusive on both bounds; an empty range is unconstrained.
- A criterion range must have `min <= max`; a malformed range is refused with `400`.
- A criterion with no constrained dimension matches zero dimensions and is never returned by the match route.
- The match score is the number of satisfied non-empty dimensions; a failed constrained dimension zeroes the score.
- A missing deal value fails a constrained dimension; an unconstrained dimension is skipped.
- The match writes a `criteria_matches` row per matched criterion and one `lend8:criteria:match:recorded` event in the same transaction.

## 3. Business Capabilities

| Capability | Business rule |
|---|---|
| Every range bound is inclusive on both bounds; an empty range is unconstrained. |
| A criterion range must have `min <= max`; a malformed range is refused with `400`. |
| A criterion with no constrained dimension matches zero dimensions and is never returned by the match route. |
| The match score is the number of satisfied non-empty dimensions; a failed constrained dimension zeroes the score. |
| A missing deal value fails a constrained dimension; an unconstrained dimension is skipped. |
| The match writes a `criteria_matches` row per matched criterion and one `lend8:criteria:match:recorded` event in the same transaction.

## 4. Business Events (Outbound)

| Event | Fires when |
|---|---|
| `lend8:criteria:criterion:saved` | A criterion is saved or changed |
| `lend8:criteria:match:recorded` | A posted deal has been scored against the active criteria |

## 5. Business Rules & Invariants

- Every range bound is inclusive on both bounds; an empty range is unconstrained.
- A criterion range must have `min <= max`; a malformed range is refused with `400`.
- A criterion with no constrained dimension matches zero dimensions and is never returned by the match route.
- The match score is the number of satisfied non-empty dimensions; a failed constrained dimension zeroes the score.
- A missing deal value fails a constrained dimension; an unconstrained dimension is skipped.
- The match writes a `criteria_matches` row per matched criterion and one `lend8:criteria:match:recorded` event in the same transaction.

## 6. Target-User Roles & Use Cases

| Role | Use case |
|---|---|
| Mortgage broker | Uses the deal, offer and amendment surfaces |
| Mortgage lender | Uses the criteria and offer surfaces |
| Compliance reviewer | Reviews records through the operator surface |
| Marketplace administrator | Monitors the service through the operator surface |

## 7. KPIs / Success Criteria

- Every mutating write commits the domain row, the outbox row and the audit
  event in one transaction.
- Every tenant row is isolated by forced row-level security.
- Every operator page resolves and reads a served data endpoint.

## 8. Dependencies & Reliance on Other Services

| Dependency | Purpose |
|---|---|
| Sentin8:Auth | Token verification and workload identity |
| Shield | Authorization decisions per action |
| Sentin8:Bus | Event transport for this service's domain events |
| Sentin8:Cron | Scheduled sweeps where the service declares one |
| Sentin8:Storage | Attached documents where the service references objects |
| Sentin8:Post | Notification delivery where the service requests one |
| Sentin8:BFF | Ingress for the Flutter apps |

## 9. Acceptance Criteria

- Every documented route enforces its scope and tenant isolation.
- Every emitted event is written to the outbox in the same transaction as the
  domain change.
- Every operator page resolves and reads a served data endpoint.

## 10. Open Business Questions

- Which external provider accounts are in scope for the first production
  tenant.
