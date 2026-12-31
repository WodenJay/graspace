use gpui_kit::KeyDownEvent;

pub fn encode(event: &KeyDownEvent) -> Option<Vec<u8>> {
    let key = &event.keystroke;
    let mods = key.modifiers;
    if mods.platform || mods.control {
        return None;
    }
    Some(match key.key.as_str() {
        "enter" => vec![b'\r'],
        "backspace" => vec![0x7f],
        "space" => vec![b' '],
        _ => key.key_char.as_ref()?.as_bytes().to_vec(),
    })
}
