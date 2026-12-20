use super::*;

#[test]
fn test_lua補完_読み込み側の全項目が対応するクラスに過不足なく宣言される() {
    // Given
    let builders = [
        COMMAND,
        SESSION,
        SESSION_FACETS,
        FANOUT,
        SEQUENCE,
        CHILD,
        WHEN,
        SWITCH,
        LOOP_GUARD,
        OBJECT_SCHEMA,
        ARRAY_SCHEMA,
        STRING_SCHEMA,
        WORKFLOW,
        COMPLETION,
    ];
    // When
    let stub = declarations();
    // Then
    for builder in builders {
        let header = format!("---@class {}\n", builder.name);
        let declared = stub
            .split_once(&header)
            .unwrap()
            .1
            .lines()
            .take_while(|line| !line.is_empty())
            .map(|line| {
                line.strip_prefix("---@field ")
                    .unwrap()
                    .split_once(' ')
                    .unwrap()
                    .0
            })
            .collect::<Vec<_>>();
        let accepted = builder
            .fields
            .iter()
            .map(|(key, optional, _)| {
                if *optional {
                    format!("{key}?")
                } else {
                    key.to_string()
                }
            })
            .collect::<Vec<_>>();
        assert_eq!(declared, accepted, "{}", builder.name);
    }
}
