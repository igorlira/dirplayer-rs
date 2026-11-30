//! MUI Xtra (Macromedia's dialog Xtra) — just its `alert` dialogs.
//!
//! Lingo: `box = new(xtra "mui")` · `answer = alert(box, [#Buttons: #YesNo, #Message: "…", #title: "…", …])`.
//! In a browser this is the page's own dialog: `#Ok` (and anything unknown) → `window.alert`, returning 1;
//! `#YesNo` / `#OkCancel` / `#YesNoCancel` → `window.confirm`, returning 1 (yes/ok) or 2 (no/cancel).
//! Moodstats' wmMsgBox / wmDialogBox use exactly this. Other MUI methods (custom windows) are accepted and
//! answer VOID.

use crate::{
    director::lingo::datum::Datum,
    player::{reserve_player_mut, reserve_player_ref, DatumRef, ScriptError},
};

pub fn is_mui(name: &str) -> bool {
    name.eq_ignore_ascii_case("mui")
}

pub fn call_instance_handler(handler: &str, _id: u32, args: &Vec<DatumRef>) -> Result<DatumRef, ScriptError> {
    if !handler.eq_ignore_ascii_case("alert") {
        return reserve_player_mut(|player| Ok(player.alloc_datum(Datum::Void)));
    }
    // read #Buttons, #Message and #title from the property list
    let (buttons, message, title) = reserve_player_ref(|player| {
        let mut out = (String::new(), String::new(), String::new());
        if let Some(Datum::PropList(pairs, _)) = args.first().map(|a| player.get_datum(a)) {
            for (k, v) in pairs {
                let key = player.get_datum(k).string_value().unwrap_or_default().to_ascii_lowercase();
                let val = player.get_datum(v).string_value().unwrap_or_default();
                match key.as_str() {
                    "buttons" => out.0 = val.to_ascii_lowercase(),
                    "message" => out.1 = val,
                    "title" => out.2 = val,
                    _ => {}
                }
            }
        }
        out
    });
    let text = if title.is_empty() { message } else { format!("{}\n\n{}", title, message) };
    let answer = match web_sys::window() {
        Some(w) if buttons.contains("yesno") || buttons.contains("okcancel") => {
            if w.confirm_with_message(&text).unwrap_or(false) { 1 } else { 2 }
        }
        Some(w) => { let _ = w.alert_with_message(&text); 1 }
        None => 1,
    };
    reserve_player_mut(|player| Ok(player.alloc_datum(Datum::Int(answer))))
}
