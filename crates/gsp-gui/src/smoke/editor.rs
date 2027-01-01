use super::*;
use gpui_kit::component::input::EditorState;

pub(crate) struct Trial(pub Entity<EditorState>);
impl Global for Trial {}

pub(super) fn exercise(case: &str, w: &mut Window, cx: &mut App) -> Result<()> {
    let start = Instant::now();
    if matches!(case, "large" | "long" | "ime") {
        let text = match case {
            "large" => "fn example() { let greeting = \"Hello, world!\"; }\n".repeat(105_000),
            "long" => "x".repeat(1_000_000),
            _ => String::new(),
        };
        let state = cx.new(|cx| {
            EditorState::new(w, cx)
                .language("rust")
                .line_number(true)
                .soft_wrap(false)
                .default_value(text)
        });
        state.focus_handle(cx).focus(w, cx);
        cx.set_global(Trial(state));
        cx.refresh_windows();
        w.render_frame(cx);
    }
    let state = cx.global::<Trial>().0.clone();
    state.update(cx, |s, cx| -> Result<()> {
        match case {
            "ime" => {
                for mark in ["ni", "nihao"] {
                    s.replace_and_mark_text_in_range(
                        None,
                        mark,
                        Some(mark.len()..mark.len()),
                        w,
                        cx,
                    );
                    ensure!(s.marked_text_range(w, cx) == Some(0..mark.len()), "no mark");
                }
                s.replace_text_in_range(None, "你好", w, cx);
                ensure!(
                    s.value() == "你好" && s.marked_text_range(w, cx).is_none(),
                    "commit failed"
                );
                s.replace_and_mark_text_in_range(None, "zh", None, w, cx);
                s.replace_text_in_range(None, "", w, cx);
                ensure!(
                    s.value() == "你好" && s.marked_text_range(w, cx).is_none(),
                    "cancel failed"
                );
                s.replace_and_mark_text_in_range(None, "shi", Some(3..3), w, cx);
                ensure!(
                    s.marked_text_range(w, cx) == Some(2..5),
                    "missing second preedit"
                );
            }
            "blur" => w.blur(cx),
            "check" => {
                ensure!(!s.focus_handle(cx).is_focused(w), "still focused");
                ensure!(
                    s.marked_text_range(w, cx).is_none(),
                    "composition stuck after blur"
                );
                s.focus(w, cx);
                s.replace_text_in_range(None, "!", w, cx);
                ensure!(s.value() == "你好shi!", "lost preedit on resume");
            }
            "edit" => {
                let len = s.text().len();
                s.replace_text_in_range(Some(len..len), "END", w, cx);
                ensure!(
                    s.cursor() == len + 3 && s.value().ends_with("END"),
                    "edit failed"
                );
            }
            _ => {}
        }
        Ok(())
    })?;
    w.render_frame(cx);
    let dir = PathBuf::from(std::env::var_os("GSP_SMOKE").unwrap());
    std::fs::write(
        dir.join(format!("risk-{case}.txt")),
        format!(
            "{} bytes {:?}",
            state.read(cx).text().len(),
            start.elapsed()
        ),
    )?;
    Ok(())
}
