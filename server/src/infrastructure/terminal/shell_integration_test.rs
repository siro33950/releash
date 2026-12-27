use super::*;

#[test]
fn test_シェル出力_終了コードや回数によらず完了通知だけを除く() {
    // Given
    for (input, expected) in [
        ("hello world\n", "hello world\n"),
        ("output\x1b]777;cmd_done;0\x07prompt$ ", "outputprompt$ "),
        ("error\x1b]777;cmd_done;1\x07$ ", "error$ "),
        ("a\x1b]777;cmd_done;0\x07b\x1b]777;cmd_done;127\x07c", "abc"),
        ("text\x1b]0;title\x07more", "text\x1b]0;title\x07more"),
        ("\x1b]777;cmd_done;-1\x07", ""),
    ] {
        // When
        let actual = strip_osc_cmd_done(input).filtered_output;
        // Then
        assert_eq!(actual, expected, "{input:?}");
    }
}
