pub(crate) mod tests {

    use releashd::test_support::integration::client_protocol::wire;
    use releashd::test_support::integration::workflow::Severity;
    use releashd::test_support::integration::workflow::WorkflowDiagnosticsFileGateway;
    use releashd::test_support::integration::workflow::WorkflowDiagnosticsQueryService;
    use releashd::test_support::integration::workflow::WorkflowDiagnosticsTarget;
    use releashd::test_support::integration::workflow::WorkflowError;
    use tempfile::TempDir;

    #[test]
    pub fn test_診断gateway_指定directoryを使う() {
        // Given
        let configured = TempDir::new().unwrap();
        let requested = TempDir::new().unwrap();
        std::fs::write(requested.path().join("broken.yml"), "name: [").unwrap();

        // When
        let report = WorkflowDiagnosticsFileGateway::new(configured.path(), configured.path())
            .diagnose_all(WorkflowDiagnosticsTarget::Directory(
                releashd::test_support::integration::workflow::DiagnosticsDirectory::new(
                    requested.path().to_path_buf(),
                )
                .unwrap(),
            ))
            .unwrap();

        // Then
        assert!(report
            .items
            .iter()
            .any(|item| item.code == "WFS001" && item.workflow_name.as_deref() == Some("broken")));
    }

    #[test]
    pub fn test_診断gateway_適用済みreportを保持する() {
        // Given
        let workflows = TempDir::new().unwrap();
        let facets = TempDir::new().unwrap();
        let expected = releashd::test_support::integration::workflow::diagnose_all(
            workflows.path(),
            facets.path(),
        )
        .unwrap();

        // When
        let actual = WorkflowDiagnosticsFileGateway::new(workflows.path(), facets.path())
            .diagnose_all(WorkflowDiagnosticsTarget::AppliedConfigDirectory)
            .unwrap();

        // Then
        assert_eq!(actual, expected);
    }

    #[test]
    pub fn test_診断gateway_存在しない指定directoryをnot_foundにする() {
        // Given
        let configured = TempDir::new().unwrap();
        let missing = configured.path().join("missing");

        // When
        let error = WorkflowDiagnosticsFileGateway::new(configured.path(), configured.path())
            .diagnose_all(WorkflowDiagnosticsTarget::Directory(
                releashd::test_support::integration::workflow::DiagnosticsDirectory::new(
                    missing.clone(),
                )
                .unwrap(),
            ))
            .unwrap_err();

        // Then
        assert!(matches!(
            error,
            WorkflowError::NotFound(message)
                if message == format!("directory does not exist: {}", missing.display())
        ));
        assert!(!missing.exists());
    }

    #[test]
    pub fn test_診断gateway_通常fileの指定をexternal_errorにする() {
        // Given
        let configured = TempDir::new().unwrap();
        let file = configured.path().join("workflow.yml");
        std::fs::write(&file, "name: workflow").unwrap();

        // When
        let error = WorkflowDiagnosticsFileGateway::new(configured.path(), configured.path())
            .diagnose_all(WorkflowDiagnosticsTarget::Directory(
                releashd::test_support::integration::workflow::DiagnosticsDirectory::new(file)
                    .unwrap(),
            ))
            .unwrap_err();

        // Then
        assert!(matches!(error, WorkflowError::Technical(_)));
    }

    #[cfg(unix)]
    #[test]
    pub fn test_診断gateway_列挙不能な指定directoryをexternal_errorにする() {
        use std::os::unix::fs::PermissionsExt;

        // Given
        let configured = TempDir::new().unwrap();
        let unreadable = configured.path().join("unreadable");
        std::fs::create_dir(&unreadable).unwrap();
        std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read_dir(&unreadable).is_ok() {
            std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o700)).unwrap();
            eprintln!(
                "skipping unreadable directory test because this process can read mode 0o000"
            );
            return;
        }

        // When
        let result = WorkflowDiagnosticsFileGateway::new(configured.path(), configured.path())
            .diagnose_all(WorkflowDiagnosticsTarget::Directory(
                releashd::test_support::integration::workflow::DiagnosticsDirectory::new(
                    unreadable.clone(),
                )
                .unwrap(),
            ));
        std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o700)).unwrap();
        let error = result.unwrap_err();

        // Then
        assert!(matches!(error, WorkflowError::Technical(_)));
    }

    const VALID_WORKFLOW: &str = r#"name: valid-fixture
description: valid diagnostics fixture
nodes:
  main:
    session:
      provider: claude
      facets:
        instruction: fixture-instruction
"#;

    const INVALID_WORKFLOW: &str = r#"name: invalid-fixture
description: invalid permission fixture
nodes:
  main:
    session:
      provider: claude
      permission: unknown
"#;

    const BOOLEAN_SCALAR_SCHEMA_WORKFLOW: &str = r#"name: boolean-scalar-schema
description: boolean scalar schema fixture
schemas:
  payload:
    type: object
    properties:
      foo: boolean
nodes:
  main:
    command: printf ok
"#;

    const NESTED_SCHEMA_REFERENCE_WORKFLOW: &str = r#"name: nested-schema-reference
description: nested schema reference fixture
schemas:
  payload:
    type: object
    properties:
      nested:
        type: object
        properties:
          child: result
  result:
    type: object
    properties:
      value: string
nodes:
  main:
    command: printf ok
"#;

    const INVALID_NESTED_ARRAY_SCHEMA_WORKFLOW: &str = r#"name: invalid-nested-array-schema
description: invalid nested array schema fixture
schemas:
  payload:
    type: object
    properties:
      values:
        type: array
        items: bad.reference
nodes:
  main:
    command: printf ok
"#;

    #[test]
    pub fn test_診断gateway_指定directoryのreport全体がfixtureごとに一致する() {
        for (files, expected) in [
            (
                &[
                    ("valid-fixture.yml", VALID_WORKFLOW),
                    (
                        "facets/instructions/fixture-instruction.md",
                        "# Fixture instruction\n",
                    ),
                ][..],
                include_str!("../fixtures/diagnostics/valid.json"),
            ),
            (
                &[("invalid-fixture.yml", INVALID_WORKFLOW)][..],
                include_str!("../fixtures/diagnostics/invalid.json"),
            ),
            (
                &[
                    ("boolean-scalar-schema.yml", BOOLEAN_SCALAR_SCHEMA_WORKFLOW),
                    (
                        "nested-schema-reference.yml",
                        NESTED_SCHEMA_REFERENCE_WORKFLOW,
                    ),
                ][..],
                include_str!("../fixtures/diagnostics/scalar_schema.json"),
            ),
            (
                &[(
                    "invalid-nested-array-schema.yml",
                    INVALID_NESTED_ARRAY_SCHEMA_WORKFLOW,
                )][..],
                include_str!("../fixtures/diagnostics/nested_schema.json"),
            ),
        ] {
            // Given
            let configured = TempDir::new().unwrap();
            std::fs::write(configured.path().join("applied-only.yml"), "name: [").unwrap();
            let requested = TempDir::new().unwrap();
            for (path, content) in files {
                let path = requested.path().join(path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, content).unwrap();
            }

            // When
            let report = WorkflowDiagnosticsFileGateway::new(configured.path(), configured.path())
                .diagnose_all(WorkflowDiagnosticsTarget::Directory(
                    releashd::test_support::integration::workflow::DiagnosticsDirectory::new(
                        requested.path().to_path_buf(),
                    )
                    .unwrap(),
                ))
                .unwrap();

            // Then
            let response = wire::DiagnoseWorkflowDirectoryResponse::try_from(report).unwrap();
            assert_eq!(
                releashd::test_support::integration::wire::from_message(
                    "releash.client.v1.DiagnosticReport",
                    &response.report.unwrap(),
                )
                .unwrap(),
                serde_json::from_str::<serde_json::Value>(expected).unwrap()
            );
        }
    }

    #[test]
    pub fn test_診断gateway_適用済みdirectoryの定義を対象にする() {
        // Given
        let configured = TempDir::new().unwrap();
        std::fs::write(configured.path().join("applied-only.yml"), "name: [").unwrap();

        // When
        let report = WorkflowDiagnosticsFileGateway::new(configured.path(), configured.path())
            .diagnose_all(WorkflowDiagnosticsTarget::AppliedConfigDirectory)
            .unwrap();

        // Then
        assert!(report
            .items
            .iter()
            .any(|item| item.severity == Severity::Error
                && item.workflow_name.as_deref() == Some("applied-only")));
        assert!(report.workflow_summaries.contains_key("applied-only"));
    }
}
