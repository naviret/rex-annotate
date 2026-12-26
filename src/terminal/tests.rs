use std::collections::VecDeque;

use super::*;

fn key(code: KeyCode) -> Event {
    Event::Key(code.into())
}

fn option(code: KeyCode) -> Event {
    Event::Key(KeyEvent::new(code, KeyModifiers::ALT))
}

/// What the reader makes of `events`, given with the milliseconds each comes after the one
/// before.
fn read_all(events: &[(u64, Event)]) -> Vec<Event> {
    let mut queue = VecDeque::from(events.to_vec());
    let mut reader = EventReader::new(|limit: Option<Duration>| match (queue.front(), limit) {
        (None, None) => Err(io::Error::other("no more events")),
        (None, Some(_)) => Ok(None),
        (Some((after, _)), Some(limit)) if Duration::from_millis(*after) > limit => Ok(None),
        _ => Ok(queue.pop_front().map(|(_, event)| event)),
    });
    std::iter::from_fn(|| reader.next_event().ok()).collect()
}

#[test]
fn a_lone_esc_is_esc() {
    assert_eq!(read_all(&[(0, key(KeyCode::Esc))]), [key(KeyCode::Esc)]);
    let later = [(0, key(KeyCode::Esc)), (200, key(KeyCode::Char('a')))];
    assert_eq!(read_all(&later), [key(KeyCode::Esc), key(KeyCode::Char('a'))]);
}

#[test]
fn a_key_right_after_esc_is_an_option_key() {
    for code in [
        KeyCode::Backspace,
        KeyCode::Char('b'),
        KeyCode::Char('x'),
        KeyCode::Left,
    ] {
        assert_eq!(read_all(&[(0, key(KeyCode::Esc)), (45, key(code))]), [option(code)]);
    }
}

#[test]
fn an_option_key_read_whole_is_unchanged() {
    let events = [(0, option(KeyCode::Backspace)), (0, key(KeyCode::Char('a')))];
    assert_eq!(read_all(&events), [option(KeyCode::Backspace), key(KeyCode::Char('a'))]);
}

#[test]
fn a_second_esc_counts_too() {
    let twice = [(0, key(KeyCode::Esc)), (10, key(KeyCode::Esc))];
    assert_eq!(read_all(&twice), [key(KeyCode::Esc), key(KeyCode::Esc)]);
    let then_option_delete = [
        (0, key(KeyCode::Esc)),
        (10, key(KeyCode::Esc)),
        (10, key(KeyCode::Backspace)),
    ];
    assert_eq!(
        read_all(&then_option_delete),
        [key(KeyCode::Esc), option(KeyCode::Backspace)]
    );
}

#[test]
fn a_paste_or_resize_after_esc_is_kept() {
    for next in [Event::Paste("text".to_string()), Event::Resize(80, 24)] {
        let events = [(0, key(KeyCode::Esc)), (10, next.clone())];
        assert_eq!(read_all(&events), [key(KeyCode::Esc), next]);
    }
}

#[test]
fn a_sequence_split_after_its_esc_is_one_key() {
    let split = |rest: &str| {
        let mut events = vec![(0, key(KeyCode::Esc))];
        events.extend(rest.chars().map(|c| (10, key(KeyCode::Char(c)))));
        events.push((200, key(KeyCode::Char('x'))));
        read_all(&events)
    };
    assert_eq!(split("[D"), [key(KeyCode::Left), key(KeyCode::Char('x'))]);
    assert_eq!(split("[3~"), [key(KeyCode::Delete), key(KeyCode::Char('x'))]);
    assert_eq!(split("[15~"), [key(KeyCode::Char('x'))]);
    assert_eq!(split("["), [key(KeyCode::Char('x'))]);
}
