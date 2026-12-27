use super::*;

#[test]
fn test_接続設定の状態_無効なトークンと未設定をスネークケースで転送する() {
    // Given / When
    let status = serde_json::to_string(&NotionConfigStatusView::InvalidToken).unwrap();
    // Then
    assert_eq!(status, r#""invalid_token""#);

    // Given / When
    let status = serde_json::to_string(&NotionConfigStatusView::NotConfigured).unwrap();
    // Then
    assert_eq!(status, r#""not_configured""#);
}

#[test]
fn test_接続設定_デバッグ表示でトークンを伏せる() {
    // Given
    let config = NotionRepoConfigView {
        api_token: "ntn_secret_token".to_string(),
        database_id: "db-1".to_string(),
        property_mapping: PropertyMappingView::default(),
    };

    // When
    let output = format!("{config:?}");
    // Then
    assert!(output.contains("[REDACTED]"));
    assert!(!output.contains("ntn_secret_token"));
}

#[test]
fn test_プロパティの対応_省略した項目に既定値を使う() {
    // Given — 空の設定
    // When
    let mapping: PropertyMappingView = toml::from_str("").unwrap();

    // Then
    assert_eq!(mapping.title, "Name");
    assert!(mapping.labels.is_empty());
    assert!(mapping.branch_name.is_empty());
    assert!(mapping.branch_prefix.is_empty());
}

#[test]
fn test_プロパティの対応_ラベルの名前と型を指定順に読み取る() {
    // Given
    let json = r#"{
            "title": "Task",
            "labels": [
                { "name": "Status", "property_type": "status" },
                { "name": "Tags", "property_type": "multi_select" }
            ],
            "branch_name": "Branch",
            "branch_prefix": "feat/"
        }"#;

    // When
    let mapping: PropertyMappingView = serde_json::from_str(json).unwrap();

    // Then
    assert_eq!(mapping.title, "Task");
    assert_eq!(mapping.labels.len(), 2);
    assert_eq!(mapping.labels[0].name, "Status");
    assert_eq!(mapping.labels[0].property_type, "status");
    assert_eq!(mapping.labels[1].name, "Tags");
    assert_eq!(mapping.labels[1].property_type, "multi_select");
    assert_eq!(mapping.branch_name, "Branch");
    assert_eq!(mapping.branch_prefix, "feat/");
}

#[test]
fn test_プロパティの対応_文字列だけのラベルを拒否する() {
    // Given
    let json = r#"{ "labels": ["Status", "Tags"] }"#;

    // When / Then
    assert!(serde_json::from_str::<PropertyMappingView>(json).is_err());
}
