//! PrintOMatic Lite Xtra (Electronic Ink) — print a document built from styled text.
//!
//! Lingo (as Moodstats' printDiary uses it):
//!   doc = new(xtra "PrintOMatic_Lite")
//!   setDocumentName(doc, name) · setMargins(doc, rect) · setTextFont/Size/Style(doc, …) · append(doc, text)
//!   if doJobSetup(doc) then print(doc)
//!
//! In a browser the "printer" is the browser's print dialog: `print` / `printPreview` open the collected
//! text as a small HTML page in a new tab, which calls `print()` itself. `doJobSetup` (the OS page-setup
//! dialog) answers TRUE. Other PrintOMatic calls are accepted and ignored.

use std::cell::RefCell;

use fxhash::FxHashMap;

use crate::{
    director::lingo::datum::Datum,
    player::{reserve_player_mut, reserve_player_ref, DatumRef, ScriptError},
};

#[derive(Default)]
struct Doc {
    name: String,
    font: String,
    size: u16,
    bold: bool,
    italic: bool,
    underline: bool,
    margins: (i32, i32, i32, i32),
    html: String,
}

thread_local! {
    static DOCS: RefCell<FxHashMap<u32, Doc>> = RefCell::new(FxHashMap::default());
    static NEXT_ID: RefCell<u32> = RefCell::new(1);
}

pub fn is_printomatic(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n == "printomatic_lite" || n == "printomatic"
}

pub fn create_instance() -> u32 {
    let id = NEXT_ID.with(|n| { let id = *n.borrow(); *n.borrow_mut() = id + 1; id });
    DOCS.with(|d| d.borrow_mut().insert(id, Doc { font: "Times New Roman".into(), size: 12, margins: (36, 36, 36, 36), ..Default::default() }));
    id
}

fn arg_string(args: &[DatumRef], i: usize) -> String {
    reserve_player_ref(|player| args.get(i).map(|a| player.get_datum(a).string_value().unwrap_or_default()).unwrap_or_default())
}

fn arg_int(args: &[DatumRef], i: usize) -> i32 {
    reserve_player_ref(|player| args.get(i).and_then(|a| player.get_datum(a).int_value().ok()).unwrap_or(0))
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub fn call_instance_handler(handler: &str, id: u32, args: &Vec<DatumRef>) -> Result<DatumRef, ScriptError> {
    let h = handler.to_ascii_lowercase();
    let mut result = Datum::Void;
    match h.as_str() {
        "setdocumentname" => { let v = arg_string(args, 0); DOCS.with(|d| if let Some(doc) = d.borrow_mut().get_mut(&id) { doc.name = v; }); }
        "settextfont" => { let v = arg_string(args, 0); DOCS.with(|d| if let Some(doc) = d.borrow_mut().get_mut(&id) { doc.font = v; }); }
        "settextsize" => { let v = arg_int(args, 0).clamp(1, 200) as u16; DOCS.with(|d| if let Some(doc) = d.borrow_mut().get_mut(&id) { doc.size = v; }); }
        "settextstyle" => {
            // a style name ("bold", "plain", "bold italic") or a list of symbols
            let v = reserve_player_ref(|player| args.first().map(|a| {
                let d = player.get_datum(a);
                match d {
                    Datum::List(_, items, _) => items.iter().map(|i| player.get_datum(i).string_value().unwrap_or_default()).collect::<Vec<_>>().join(" "),
                    _ => d.string_value().unwrap_or_default(),
                }
            }).unwrap_or_default()).to_ascii_lowercase();
            DOCS.with(|d| if let Some(doc) = d.borrow_mut().get_mut(&id) {
                doc.bold = v.contains("bold");
                doc.italic = v.contains("italic");
                doc.underline = v.contains("underline");
            });
        }
        "setmargins" => {
            let m = reserve_player_ref(|player| args.first().and_then(|a| player.get_datum(a).to_rect_inline().ok()).map(|(r, _)| (r[0] as i32, r[1] as i32, r[2] as i32, r[3] as i32)));
            if let Some(m) = m { DOCS.with(|d| if let Some(doc) = d.borrow_mut().get_mut(&id) { doc.margins = m; }); }
        }
        "append" => {
            let text = arg_string(args, 0);
            DOCS.with(|d| if let Some(doc) = d.borrow_mut().get_mut(&id) {
                let style = format!(
                    "font-family:'{}',serif;font-size:{}pt;font-weight:{};font-style:{};text-decoration:{}",
                    doc.font.replace('\'', ""), doc.size,
                    if doc.bold { "bold" } else { "normal" }, if doc.italic { "italic" } else { "normal" },
                    if doc.underline { "underline" } else { "none" },
                );
                let body = esc(&text).replace("\r\n", "\n").replace('\r', "\n").replace('\n', "<br>");
                doc.html.push_str(&format!("<span style=\"{}\">{}</span>", style, body));
            });
        }
        "newpage" => { DOCS.with(|d| if let Some(doc) = d.borrow_mut().get_mut(&id) { doc.html.push_str("<div style=\"break-after:page\"></div>"); }); }
        "reset" => { DOCS.with(|d| if let Some(doc) = d.borrow_mut().get_mut(&id) { doc.html.clear(); }); }
        "dojobsetup" => result = Datum::Int(1),
        "print" | "printpreview" => {
            let page = DOCS.with(|d| d.borrow().get(&id).map(|doc| format!(
                "<!doctype html><meta charset=\"utf-8\"><title>{}</title><style>@page{{margin:0}}body{{margin:{}px {}px {}px {}px}}</style><body>{}<script>addEventListener('load',()=>print())</script>",
                esc(&doc.name), doc.margins.1, doc.margins.2, doc.margins.3, doc.margins.0, doc.html,
            )));
            if let Some(page) = page {
                result = Datum::Int(open_print_page(&page) as i32);
            }
        }
        _ => {}
    }
    reserve_player_mut(|player| Ok(player.alloc_datum(result)))
}

fn open_print_page(html: &str) -> bool {
    let parts = js_sys::Array::new();
    parts.push(&wasm_bindgen::JsValue::from_str(html));
    let opts = web_sys::BlobPropertyBag::new();
    opts.set_type("text/html");
    let Ok(blob) = web_sys::Blob::new_with_str_sequence_and_options(&parts, &opts) else { return false };
    let Ok(url) = web_sys::Url::create_object_url_with_blob(&blob) else { return false };
    web_sys::window().map_or(false, |w| w.open_with_url_and_target(&url, "_blank").is_ok())
}
