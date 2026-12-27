mod client_tests {
    use super::super::*;
    use prost::Message;
    use serde_json::json;

    #[test]
    fn test_型付き応答_protoが成功と失敗を排他的に保持する() {
        // Given / When / Then
        for (command, result) in [
            ("update_external_editor", Ok(Json::Null)),
            ("start_workflow", Ok(json!({"executionId":"/日本語"}))),
            (
                "start_workflow",
                Err(json!({"code":"INVALID_REQUEST","message":"invalid"})),
            ),
            ("start_workflow", Err(json!("failure"))),
        ] {
            let decoded = match result.clone() {
                Ok(value) => {
                    let message = CommandResult::from_value(command, value).unwrap();
                    Ok(from_value(
                        CommandResult::decode(message.encode_to_vec().as_slice()).unwrap(),
                    )
                    .unwrap())
                }
                Err(error) => {
                    let message: CommandError =
                        to_message("releash.client.v1.CommandError", error).unwrap();
                    let error = crate::adaptor::presenter::connect::command_error(
                        super::super::CommandFailure {
                            message: None,
                            kind: connectrpc::ErrorCode::Internal,
                            detail: message,
                        },
                    );
                    use base64::Engine;
                    let bytes = base64::engine::general_purpose::STANDARD_NO_PAD
                        .decode(error.details[0].value.as_ref().unwrap())
                        .unwrap();
                    Err(from_value(CommandError::decode(bytes.as_slice()).unwrap()).unwrap())
                }
            };
            assert_eq!(decoded, result);
        }
    }

    #[test]
    fn test_応答の変換_型に合わない値なら失敗を返す() {
        // Given / When
        let error = crate::adaptor::presenter::client::value::<_, WorkspaceCenterTab>(
            "invalid".to_string(),
        )
        .unwrap_err();
        // Then
        assert_eq!(from_value(error).unwrap()["code"], "INVALID_RESPONSE");
    }

    #[test]
    fn test_端末出力_最大の連番と日本語を保持する() {
        // Given
        let output = crate::adaptor::presenter::terminal::TerminalSurfaceStreamItemV1::Output {
            sequence: u64::MAX,
            data: "日本語".into(),
        };
        // When
        let message = TerminalEvent::from(output);
        // Then
        assert_eq!(
            message,
            TerminalEvent {
                item: Some(terminal_event::Item::Output(TerminalOutput {
                    sequence: u64::MAX,
                    data: "日本語".into(),
                })),
            }
        );
        assert_eq!(
            TerminalEvent::decode(message.encode_to_vec().as_slice()).unwrap(),
            message
        );
    }

    #[test]
    fn test_一覧更新_引数なしの要求と空の応答をprotobuf往復で保持する() {
        // Given / When
        let request = CommandRequest::from_value("refresh_workspaces", json!({})).unwrap();
        let decoded = CommandRequest::decode(request.encode_to_vec().as_slice()).unwrap();
        // Then
        assert_eq!(
            decoded.into_value().unwrap(),
            ("refresh_workspaces", json!({}))
        );
        assert_eq!(
            CommandResult::from_value("refresh_workspaces", Json::Null)
                .unwrap()
                .into_value()
                .unwrap(),
            ("refresh_workspaces", Json::Null)
        );
    }
}
