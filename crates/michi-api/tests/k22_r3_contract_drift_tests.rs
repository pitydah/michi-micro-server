use axum::http::Method;
use michi_api::access::{route_policy_for, AccessScope, PresetProfile, RoutePolicy};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn policy_descriptor(p: RoutePolicy) -> String {
    match p {
        RoutePolicy::AdminOnly => "admin_only".to_string(),
        RoutePolicy::AnyAuthenticated => "any_authenticated".to_string(),
        RoutePolicy::RequireScope(sc) => format!("scope:{}", sc.as_str()),
        RoutePolicy::RequireAllScopes(scs) => {
            let joined: Vec<&str> = scs.iter().map(|s| s.as_str()).collect();
            format!("all_scopes:{}", joined.join(","))
        }
        RoutePolicy::Deny => "deny".to_string(),
    }
}

#[test]
fn test_r3_b04_single_contractual_truth_zero_drift() {
    let bundle_path = repo_root()
        .join("docs")
        .join("k22-r3")
        .join("R3_CONTRACT_BUNDLE")
        .join("canonical_scopes_presets.json");
    let raw = std::fs::read_to_string(&bundle_path)
        .unwrap_or_else(|e| panic!("failed reading {}: {e}", bundle_path.display()));
    let bundle: Value = serde_json::from_str(&raw).expect("valid contract bundle JSON");

    // 1. Exact set equality for AccessScope::ALL
    let doc_all: BTreeSet<String> = bundle["all_scopes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    let code_all: BTreeSet<String> = AccessScope::ALL
        .iter()
        .map(|s| s.as_str().to_string())
        .collect();
    assert_eq!(
        doc_all, code_all,
        "all_scopes drifted between Rust and contract bundle"
    );

    // 2. Exact set equality for AccessScope::DELEGATABLE
    let doc_del: BTreeSet<String> = bundle["delegatable_scopes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    let code_del: BTreeSet<String> = AccessScope::DELEGATABLE
        .iter()
        .map(|s| s.as_str().to_string())
        .collect();
    assert_eq!(doc_del, code_del, "delegatable_scopes drifted");

    // 3. Exact set equality for PresetProfile::ALL and every preset expansion
    let doc_presets = bundle["preset_profiles"].as_object().unwrap();
    let code_preset_names: BTreeSet<String> = PresetProfile::ALL
        .iter()
        .map(|p| p.as_str().to_string())
        .collect();
    let doc_preset_names: BTreeSet<String> = doc_presets.keys().cloned().collect();
    assert_eq!(
        doc_preset_names, code_preset_names,
        "preset_profiles set drifted"
    );

    for preset in PresetProfile::ALL {
        let doc_expanded: BTreeSet<String> = doc_presets[preset.as_str()]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        let code_expanded: BTreeSet<String> = preset
            .expand_scopes()
            .iter()
            .map(|s| s.as_str().to_string())
            .collect();
        assert_eq!(
            doc_expanded,
            code_expanded,
            "preset '{}' expansion drifted",
            preset.as_str()
        );
    }

    // 4. Negative control: every rejected alias MUST parse as None in both AccessScope & PresetProfile
    for alias_val in bundle["rejected_non_canonical_aliases"].as_array().unwrap() {
        let alias = alias_val.as_str().unwrap();
        assert!(
            AccessScope::parse(alias).is_none(),
            "non-canonical alias '{alias}' MUST NOT parse as AccessScope"
        );
        assert!(
            PresetProfile::parse(alias).is_none(),
            "non-canonical alias '{alias}' MUST NOT parse as PresetProfile"
        );
    }

    // 5. Endpoint policy table matches live route_policy_for() 1:1
    for ep in bundle["msh_endpoints"].as_array().unwrap() {
        let method = Method::from_bytes(ep["method"].as_str().unwrap().as_bytes()).unwrap();
        let path = ep["path"].as_str().unwrap();
        let expected_policy = ep["policy"].as_str().unwrap();
        let actual_policy = policy_descriptor(route_policy_for(&method, path));
        assert_eq!(
            actual_policy, expected_policy,
            "route_policy_for({method} {path}) drifted from contract bundle"
        );
    }

    // 6. Negative control: unknown path MUST fail closed as Deny
    assert_eq!(
        policy_descriptor(route_policy_for(&Method::GET, "/api/v1/does-not-exist-r3")),
        "deny"
    );
    assert_eq!(
        policy_descriptor(route_policy_for(
            &Method::GET,
            "/api/v1/tracks/../admin/access/grants"
        )),
        "deny"
    );
}
