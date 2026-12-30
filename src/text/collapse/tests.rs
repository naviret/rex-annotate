use super::*;
use crate::store::JsonObject;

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

fn ann(selection: &str, comment: &str) -> Annotation {
    Annotation {
        id: "a1".to_string(),
        block: "block:1".to_string(),
        captured_at: String::new(),
        selection: selection.to_string(),
        comment: comment.to_string(),
        edited_at: None,
        unknown_fields: JsonObject::new(),
    }
}

#[test]
fn first_lines_are_trimmed_and_cut() {
    let long = "é".repeat(70);
    let want = format!("\"{}\"  - {}", "é".repeat(60), "✓".repeat(60));
    assert_eq!(
        first_lines(&ann(&format!("\n  \t\n {long} \nmore"), &"✓".repeat(61)), 60),
        want
    );
    assert_eq!(first_lines(&ann("", "\n note\n"), 60), "(no selection)  - note");
    assert_eq!(first_lines(&ann(" \n\t", ""), 60), "(no selection)");
}
