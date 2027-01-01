use super::releash_stub;

#[test]
fn test_lua補完_会話を引き継ぐ範囲の候補は子の引数だけに宣言する() {
    // Given
    let expected = [(
        "ReleashChildOptions",
        r#"---@field lifetime? "transient"|"scoped"|"singleton""#,
    )];
    // When
    let stub = releash_stub();
    // Then
    let fields = stub
        .split("---@class ")
        .skip(1)
        .flat_map(|class| {
            let (name, body) = class.split_once('\n').unwrap();
            body.lines()
                .filter(|line| line.starts_with("---@field lifetime"))
                .map(move |field| (name, field))
        })
        .collect::<Vec<_>>();
    assert_eq!(fields, expected);
}
