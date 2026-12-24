use super::*;

#[test]
fn collapse_keeps_the_first_and_last_lines() {
    let collapsed = |text: &str, max_lines| -> Vec<String> {
        collapse(text, max_lines).iter().map(CollapsedLine::to_string).collect()
    };
    let text: Vec<String> = (1..=40).map(|n| n.to_string()).collect();
    let text = text.join("\n");
    assert_eq!(collapsed(&text, 7), ["1", "2", "3", "… +34 lines …", "38", "39", "40"]);
    assert_eq!(collapsed(&text, 6), ["1", "2", "… +35 lines …", "38", "39", "40"]);
    assert_eq!(collapsed(&text, 1), ["1", "… +38 lines …", "40"]);
    assert_eq!(collapsed("a\nb\n\n", 7), ["a", "b"]);
    assert_eq!(collapsed("a\nb\nc", 3), ["a", "b", "c"]);
    assert_eq!(collapsed("", 7), [""]);
}
