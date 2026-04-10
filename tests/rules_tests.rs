use std::path::PathBuf;

use oak::rules::RuleEngine;

#[test]
fn matching_files_become_rule_violations() {
    let engine = RuleEngine::new(&["*.pem".to_string()]).expect("rule engine");
    let (staged, violations) = engine.filter(vec![PathBuf::from("certs/server.pem")]);

    assert!(staged.is_empty());
    assert_eq!(violations.len(), 1);
    assert_eq!(violations[0].path, PathBuf::from("certs/server.pem"));
    assert_eq!(violations[0].matched_rule, "*.pem");
}

#[test]
fn non_matching_files_are_staged() {
    let engine = RuleEngine::new(&["*.pem".to_string()]).expect("rule engine");
    let (staged, violations) = engine.filter(vec![PathBuf::from("src/lib.rs")]);

    assert_eq!(staged, vec![PathBuf::from("src/lib.rs")]);
    assert!(violations.is_empty());
}

#[test]
fn directory_patterns_exclude_nested_paths() {
    let engine = RuleEngine::new(&["secrets/".to_string()]).expect("rule engine");
    let (staged, violations) = engine.filter(vec![
        PathBuf::from("secrets/api_key.txt"),
        PathBuf::from("src/lib.rs"),
    ]);

    assert_eq!(staged, vec![PathBuf::from("src/lib.rs")]);
    assert_eq!(violations.len(), 1);
    assert_eq!(violations[0].matched_rule, "secrets/");
}

#[test]
fn dot_env_pattern_matches_expected_files() {
    let engine = RuleEngine::new(&[".env*".to_string()]).expect("rule engine");
    let (_, violations) = engine.filter(vec![
        PathBuf::from(".env"),
        PathBuf::from(".env.production"),
        PathBuf::from("app/.env.local"),
    ]);

    assert_eq!(violations.len(), 3);
}

#[test]
fn pem_pattern_matches_in_any_subdirectory() {
    let engine = RuleEngine::new(&["*.pem".to_string()]).expect("rule engine");
    let (_, violations) = engine.filter(vec![
        PathBuf::from("server.pem"),
        PathBuf::from("certs/server.pem"),
    ]);

    assert_eq!(violations.len(), 2);
}

#[test]
fn empty_exclude_list_excludes_nothing() {
    let engine = RuleEngine::new(&[]).expect("rule engine");
    let (staged, violations) = engine.filter(vec![PathBuf::from("src/main.rs")]);

    assert_eq!(staged, vec![PathBuf::from("src/main.rs")]);
    assert!(violations.is_empty());
}
