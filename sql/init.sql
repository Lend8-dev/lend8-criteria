-- SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
-- SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
-- SPDX-FileCopyrightText: Copyright Contributors to the Lend8:Criteria
-- SPDX-License-Identifier: Apache-2.0

-- Lend8:Criteria - schema `criteria`: lender criteria boxes and the deal match
-- result. Every range bound is optional; an empty range is unconstrained.

CREATE SCHEMA IF NOT EXISTS criteria;

CREATE TABLE IF NOT EXISTS criteria.criteria (
    id              UUID NOT NULL,
    env_id          UUID NOT NULL,
    lender_id       UUID NOT NULL,
    name            TEXT NOT NULL,
    active          BOOLEAN NOT NULL DEFAULT true,
    credit_score_min    DOUBLE PRECISION,
    credit_score_max    DOUBLE PRECISION,
    income_yearly_min   DOUBLE PRECISION,
    income_yearly_max   DOUBLE PRECISION,
    gds_min             DOUBLE PRECISION,
    gds_max             DOUBLE PRECISION,
    tds_min             DOUBLE PRECISION,
    tds_max             DOUBLE PRECISION,
    property_value_min  DOUBLE PRECISION,
    property_value_max  DOUBLE PRECISION,
    amount_min          DOUBLE PRECISION,
    amount_max          DOUBLE PRECISION,
    ltv_min             DOUBLE PRECISION,
    ltv_max             DOUBLE PRECISION,
    property_types  TEXT[] NOT NULL DEFAULT '{}',
    purposes        TEXT[] NOT NULL DEFAULT '{}',
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (env_id, id),
    UNIQUE (env_id, lender_id, name),
    CHECK (credit_score_min IS NULL OR credit_score_max IS NULL OR credit_score_min <= credit_score_max),
    CHECK (income_yearly_min IS NULL OR income_yearly_max IS NULL OR income_yearly_min <= income_yearly_max),
    CHECK (gds_min IS NULL OR gds_max IS NULL OR gds_min <= gds_max),
    CHECK (tds_min IS NULL OR tds_max IS NULL OR tds_min <= tds_max),
    CHECK (property_value_min IS NULL OR property_value_max IS NULL OR property_value_min <= property_value_max),
    CHECK (amount_min IS NULL OR amount_max IS NULL OR amount_min <= amount_max),
    CHECK (ltv_min IS NULL OR ltv_max IS NULL OR ltv_min <= ltv_max)
);
CREATE INDEX IF NOT EXISTS idx_criteria_active ON criteria.criteria (env_id, active);
CREATE INDEX IF NOT EXISTS idx_criteria_lender ON criteria.criteria (env_id, lender_id);

CREATE TABLE IF NOT EXISTS criteria.criteria_matches (
    id              UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    env_id          UUID NOT NULL,
    mortgage_id     UUID NOT NULL,
    criterion_id    UUID NOT NULL,
    score           INTEGER NOT NULL CHECK (score > 0),
    recorded_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (env_id, mortgage_id, criterion_id)
);
CREATE INDEX IF NOT EXISTS idx_criteria_matches_mortgage
    ON criteria.criteria_matches (env_id, mortgage_id);

ALTER TABLE criteria.criteria ENABLE ROW LEVEL SECURITY;
ALTER TABLE criteria.criteria FORCE ROW LEVEL SECURITY;
CREATE POLICY criteria_criteria_tenant ON criteria.criteria
    USING (sentin8_context_initialized() AND env_id = sentin8_current_env_id())
    WITH CHECK (sentin8_context_initialized() AND env_id = sentin8_current_env_id());

ALTER TABLE criteria.criteria_matches ENABLE ROW LEVEL SECURITY;
ALTER TABLE criteria.criteria_matches FORCE ROW LEVEL SECURITY;
CREATE POLICY criteria_criteria_matches_tenant ON criteria.criteria_matches
    USING (sentin8_context_initialized() AND env_id = sentin8_current_env_id())
    WITH CHECK (sentin8_context_initialized() AND env_id = sentin8_current_env_id());

-- Local outbox (DBX producer path: written in the same transaction as the
-- domain change; the shell's relay drains it to Sentin8:Bus).
CREATE TABLE IF NOT EXISTS criteria.outbox (
    id                  UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    env_id              UUID NOT NULL,
    event_type          TEXT NOT NULL,
    stream_family       TEXT NOT NULL,
    payload             JSONB NOT NULL,
    publisher_id_token  TEXT,
    publisher_subject   TEXT,
    relayed             BOOLEAN NOT NULL DEFAULT false,
    relayed_at          TIMESTAMPTZ,
    relay_attempts      INTEGER NOT NULL DEFAULT 0,
    next_retry_at       TIMESTAMPTZ,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS idx_criteria_outbox_unrelayed
    ON criteria.outbox (created_at) WHERE relayed = false;
ALTER TABLE criteria.outbox ENABLE ROW LEVEL SECURITY;
ALTER TABLE criteria.outbox FORCE ROW LEVEL SECURITY;
CREATE POLICY criteria_outbox_select ON criteria.outbox FOR SELECT
    USING (sentin8_context_initialized() AND env_id = sentin8_current_env_id());
CREATE POLICY criteria_outbox_insert ON criteria.outbox FOR INSERT
    WITH CHECK (sentin8_context_initialized() AND env_id = sentin8_current_env_id());
CREATE POLICY criteria_outbox_update ON criteria.outbox FOR UPDATE
    USING (sentin8_context_initialized() AND env_id = sentin8_current_env_id());

CREATE OR REPLACE FUNCTION criteria.criteria_notify_outbox() RETURNS TRIGGER
LANGUAGE plpgsql AS $fn$
BEGIN
    PERFORM pg_notify('criteria_outbox_changed', '');
    RETURN NEW;
END;
$fn$;
DROP TRIGGER IF EXISTS criteria_outbox_notify ON criteria.outbox;
CREATE TRIGGER criteria_outbox_notify AFTER INSERT ON criteria.outbox
    FOR EACH ROW EXECUTE FUNCTION criteria.criteria_notify_outbox();

-- Local audit spill journal (pushed to Sentin8:Sys by the shell).
CREATE TABLE IF NOT EXISTS criteria.audit_journal (
    id              UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    env_id          UUID NOT NULL,
    action          TEXT NOT NULL,
    target_resource_type TEXT,
    target_resource_id    TEXT,
    actor_user_id   TEXT,
    actor_subject_type TEXT,
    severity        TEXT NOT NULL DEFAULT 'info',
    correlation_id  TEXT,
    before_state    JSONB,
    after_state     JSONB,
    details         JSONB,
    pushed          BOOLEAN NOT NULL DEFAULT false,
    pushed_at       TIMESTAMPTZ,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS idx_criteria_audit_journal_unpushed
    ON criteria.audit_journal (created_at) WHERE pushed = false;
ALTER TABLE criteria.audit_journal ENABLE ROW LEVEL SECURITY;
ALTER TABLE criteria.audit_journal FORCE ROW LEVEL SECURITY;
CREATE POLICY criteria_audit_journal_dml ON criteria.audit_journal
    USING (sentin8_context_initialized() AND env_id = sentin8_current_env_id())
    WITH CHECK (sentin8_context_initialized() AND env_id = sentin8_current_env_id());

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'lend8_criteria_service') THEN
        ALTER ROLE lend8_criteria_service SET search_path = criteria, public;
        GRANT USAGE ON SCHEMA criteria TO lend8_criteria_service;
        GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA criteria TO lend8_criteria_service;
        GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA criteria TO lend8_criteria_service;
    END IF;
END $$;
