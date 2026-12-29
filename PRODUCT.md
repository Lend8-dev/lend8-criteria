<!--
SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
SPDX-FileCopyrightText: Copyright Contributors to the Lend8:Criteria
SPDX-License-Identifier: Apache-2.0
-->

# Lend8:Criteria - lender criteria boxes and the deal match.

Lender criteria boxes and the deal match.

## Use cases

- Every range bound is inclusive on both bounds; an empty range is unconstrained.
- A criterion range must have `min <= max`; a malformed range is refused with `400`.
- A criterion with no constrained dimension matches zero dimensions and is never returned by the match route.
- The match score is the number of satisfied non-empty dimensions; a failed constrained dimension zeroes the score.
- A missing deal value fails a constrained dimension; an unconstrained dimension is skipped.
- The match writes a `criteria_matches` row per matched criterion and one `lend8:criteria:match:recorded` event in the same transaction.

## Full documentation

See [README.md](README.md), [DESIGN.md](DESIGN.md) and [BUSINESS.md](BUSINESS.md).
