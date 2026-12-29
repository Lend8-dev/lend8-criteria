// SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
// SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
// SPDX-FileCopyrightText: Copyright Contributors to the Lend8:Criteria
// SPDX-License-Identifier: Apache-2.0

//! Service self-registration data for Lend8:Criteria (`DESIGN.md` §8).

use sentin8::registration::{
    AdminScope, AdminUi, AdminUiPage, ErrorCode, EventTriggerDecl, M2mGrant, PgRole,
    PolicySetDecl, Registration,
    SqlMigration,
};

const PG_ROLES: &[PgRole] = &[PgRole {
    scope: "lend8:criteria:read,lend8:criteria:write",
    role: "lend8_criteria_service",
    bypass_rls: false,
    database: "lend8",
    cross_schema_grants: &[],
}];

const M2M_GRANTS: &[M2mGrant] = &[
    M2mGrant {
        workload: "lend8:criteria",
        scopes: &[
            "sentin8:bus:produce",
            "sentin8:bus:consume",
            "sentin8:stat:measure",
            "lend8:criteria:admin",
        
            "sentin8:post:write",],
    },
    M2mGrant {
        workload: "criteria",
        scopes: &[
            "sentin8:bus:produce",
            "sentin8:bus:consume",
            "sentin8:stat:measure",
            "lend8:criteria:admin",
        ],
    },
    M2mGrant {
        workload: "criteria-audit",
        scopes: &["sentin8:sys:audit:write"],
    },
    M2mGrant {
        workload: "lend8:criteria-policy",
        scopes: &["sentin8:bus:consume", "sentin8:stat:measure"],
    },
    M2mGrant {
        workload: "criteria-policy",
        scopes: &["sentin8:stat:measure"],
    },
    M2mGrant {
        workload: "lend8-criteria-tls",
        scopes: &["sentin8:sys:instances:read"],
    },
];

const ADMIN_SCOPES: &[AdminScope] = &[
    AdminScope::Typed {
        role: "lend8:criteria:admin",
        scope: "lend8:criteria:criteria:read",
    },
    AdminScope::Typed {
        role: "lend8:criteria:admin",
        scope: "lend8:criteria:criteria:write",
    },
];

const SCOPE_MIRROR_POLICIES: &str = "permit(principal, action == Action::\"lend8:criteria:criteria:read\", resource) when { principal.scopes.contains(\"lend8:criteria:criteria:read\") };\n\
permit(principal, action == Action::\"lend8:criteria:criteria:read\", resource) when { principal.scopes.contains(\"sentin8:sys:admin\") };\n\
permit(principal, action == Action::\"lend8:criteria:criteria:write\", resource) when { principal.scopes.contains(\"lend8:criteria:criteria:write\") };\n\
permit(principal, action == Action::\"lend8:criteria:criteria:write\", resource) when { principal.scopes.contains(\"sentin8:sys:admin\") };\n";

const ADMIN_UI_PAGES: &[AdminUiPage] = &[
    AdminUiPage {
        route: "overview",
        label: "Overview",
        ui_endpoint: "/v1/admin/ui/overview",
        data_endpoint: "/v1/admin/overview",
        icon: "0xe1b1",
    },
    AdminUiPage {
        route: "criteria",
        label: "Criteria",
        ui_endpoint: "/v1/admin/ui/criteria",
        data_endpoint: "/v1/admin/criteria",
        icon: "0xe88a",
    },
    AdminUiPage {
        route: "criteria/new",
        label: "New Criterion",
        ui_endpoint: "/v1/admin/ui/criteria/new",
        data_endpoint: "/v1/admin/criteria",
        icon: "0xe148",
    },
    AdminUiPage {
        route: "settings",
        label: "Settings",
        ui_endpoint: "/v1/admin/ui/settings",
        data_endpoint: "/v1/admin/settings",
        icon: "0xe8b8",
    },
];

/// The admin UI page routes this service publishes (contract-test input).
#[allow(dead_code)]
pub fn admin_ui_pages() -> Vec<&'static str> {
    ADMIN_UI_PAGES.iter().map(|page| page.route).collect()
}

const POLICIES: &[PolicySetDecl] = &[PolicySetDecl {
    policy_set_name: "scope-mirror",
    description:
        "Action-granular scope permits for lend8:criteria over the live effective scope set.",
    policies: SCOPE_MIRROR_POLICIES,
    schema: None,
    mode: "enforced",
    default_enabled: true,
}];

const ERROR_CODES: &[ErrorCode] = &[
    ErrorCode {
        enum_name: "Invalid",
        error_code: "lend8.criteria.invalid",
        status_code: 400,
    },
    ErrorCode {
        enum_name: "NotFound",
        error_code: "lend8.criteria.not_found",
        status_code: 404,
    },
];

static EVENT_TRIGGERS: std::sync::LazyLock<Vec<EventTriggerDecl>> =
    std::sync::LazyLock::new(|| {
        vec![EventTriggerDecl {
            event_type: "lend8:mortgages:mortgage:posted",
            target: serde_json::json!({
                "kind": "direct",
                "service": "lend8:criteria",
                "consumer_group": "lend8:criteria:events"
            }),
            consumer_group: "lend8:criteria:events",
            retry: serde_json::json!({ "max_retries": 3, "backoff": "exponential" }),
        }]
    });

const SQL_1_INIT: &str = include_str!("../sql/init.sql");

/// Static service identity used by registration and drift tests.
#[allow(dead_code)]
pub fn service_info() -> (&'static str, &'static str, &'static str, &'static str) {
    (
        "lend8:criteria",
        "lend8-criteria",
        "/v1/health",
        "/openapi.json",
    )
}

/// Print the registration JSON for a requested section.
pub fn print(section: Option<String>) -> anyhow::Result<()> {
    #[cfg(not(test))]
    let dump: fn() -> serde_json::Value = crate::OPENAPI_DUMP;
    #[cfg(test)]
    let dump: fn() -> serde_json::Value = || serde_json::Value::Null;

    let reg = Registration {
        service_type: "lend8:criteria",
        subdomain: "lend8-criteria",
        exposure: "internal",
        health_path: "/v1/health",
        admin_scopes: ADMIN_SCOPES,
        error_codes: ERROR_CODES,
        consent_providers: &[],
        consent_flows: &[],
        admin_ui: Some(AdminUi {
            label: "Criteria",
            icon: "0xe88a",
            service_flag: "lend8:criteria",
            pages: ADMIN_UI_PAGES,
        }),
        sql_migrations: vec![SqlMigration {
            version: 1,
            name: "init",
            sql: SQL_1_INIT,
        }],
        pg_roles: PG_ROLES,
        policies: POLICIES,
        relations: &[],
        event_triggers: EVENT_TRIGGERS.as_slice(),
        schedules: &[],
        audit_findings: None,
        service_actions: None,
        m2m_grants: Some(M2M_GRANTS),
        openapi_url: "/openapi.json",
        openapi: dump,
    };
    sentin8::registration::print_registration(section, &reg, dump)
}
