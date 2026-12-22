//! Text-media subset of the Creativity SWImport/SWExport Xtras.
//!
//! Files live in an origin-local virtual filesystem, scoped to the loaded
//! movie's real URL. No host filesystem permissions or network writes are used.
//! Unsupported member types return failure rather than reporting a fake export.

use std::collections::{BTreeMap, VecDeque};

use serde::{Deserialize, Serialize};

use crate::director::lingo::datum::{Datum, DatumType};
use crate::player::{
    DatumRef, ScriptError,
    cast_member::CastMemberType,
    handlers::datum_handlers::cast_member_ref::CastMemberRefHandlers,
    reserve_player_mut, reserve_player_ref,
    symbols::{builtin::BuiltInSymbol, symbol::Symbol},
};

const OK: i32 = 0;
const FAILURE: i32 = -1;
const ROOT: &str = "swmedia:/";

#[derive(Clone, Debug, Deserialize, Serialize)]
struct StoredFile {
    name: String,
    text: String,
}

type Files = BTreeMap<String, StoredFile>;

pub struct ShockwaveMediaXtra;

impl ShockwaveMediaXtra {
    pub fn global_property(name: &str) -> Option<Datum> {
        match name.to_ascii_lowercase().as_str() {
            "swimhub" => Some(Datum::String(
                "Shockwave Import Xtra (DirPlayer text media)".to_string(),
            )),
            "swexhub" => Some(Datum::String(
                "Shockwave Export Xtra (DirPlayer text media)".to_string(),
            )),
            _ => None,
        }
    }

    pub fn has_static_handler(name: &str) -> bool {
        matches!(
            name.to_ascii_lowercase().as_str(),
            "swimhub"
                | "swexhub"
                | "swimuniquefolderpath"
                | "swimdeletecontents"
                | "swimgetcontents"
        )
    }

    pub fn call_handler(name: &str, args: &[DatumRef]) -> Result<DatumRef, ScriptError> {
        // Member setters acquire the VM themselves. Do not hold a mutable VM
        // reference across a setter or a browser storage call.
        let alloc = |value| reserve_player_mut(|p| p.alloc_datum(value));
        if let Some(value) = Self::global_property(name) {
            return Ok(alloc(value));
        }
        let argument = |index: usize| -> Option<Datum> {
            args.get(index)
                .map(|r| reserve_player_ref(|p| p.get_datum(r).clone()))
        };
        let string_arg = |index: usize| -> Option<String> { argument(index)?.string_value().ok() };
        let storage_key = reserve_player_ref(|p| {
            let base = p
                .net_manager
                .base_path
                .as_ref()
                .map(|url| url.as_str())
                .unwrap_or(&p.movie.base_path);
            // Keep the path and movie name unambiguous, including nested names.
            format!(
                "dirplayer.swmedia.v1:{}:{}{}",
                base.len(),
                base,
                p.movie.file_name
            )
        });
        let result = match name.to_ascii_lowercase().as_str() {
            "swimuniquefolderpath" => {
                let Some(key) = string_arg(0) else {
                    return Ok(alloc(Datum::Int(FAILURE)));
                };
                // A stable reversible encoding keeps arbitrary key strings
                // from introducing path separators or colliding by case.
                let encoded: String = key.as_bytes().iter().map(|b| format!("{b:02x}")).collect();
                Datum::String(format!("{ROOT}{encoded}/"))
            }
            "swexexportmedia" | "swimimportmedia" => {
                let exporting = name.eq_ignore_ascii_case("swexExportMedia");
                let (member_arg, folder_arg, file_arg) =
                    if exporting { (0, 1, 2) } else { (2, 0, 1) };
                let member_ref = match argument(member_arg) {
                    Some(Datum::CastMember(r)) => r,
                    _ => return Ok(alloc(Datum::Int(FAILURE))),
                };
                let Some(folder) = string_arg(folder_arg) else {
                    return Ok(alloc(Datum::Int(FAILURE)));
                };
                let Some(file_name) = string_arg(file_arg) else {
                    return Ok(alloc(Datum::Int(FAILURE)));
                };
                let Some(path) = file_path(&folder, &file_name) else {
                    return Ok(alloc(Datum::Int(FAILURE)));
                };
                let is_text = reserve_player_ref(|player| {
                    player
                        .movie
                        .cast_manager
                        .find_member_by_ref(&member_ref)
                        .map(|m| {
                            matches!(
                                m.member_type,
                                CastMemberType::Field(_) | CastMemberType::Text(_)
                            )
                        })
                        .unwrap_or(false)
                });
                if !is_text {
                    return Ok(alloc(Datum::Int(FAILURE)));
                }
                let status = if exporting {
                    let text = reserve_player_mut(|player| {
                        CastMemberRefHandlers::get_prop(
                            player,
                            &member_ref,
                            Symbol::builtin(BuiltInSymbol::Text),
                        )
                    })?
                    .string_value()?;
                    update_files(&storage_key, |files| {
                        files.insert(
                            path,
                            StoredFile {
                                name: file_name,
                                text,
                            },
                        );
                    })
                    .map(|_| OK)
                    .unwrap_or(FAILURE)
                } else {
                    match load_files(&storage_key)
                        .ok()
                        .and_then(|f| f.get(&path).cloned())
                    {
                        Some(file) => {
                            CastMemberRefHandlers::set_prop(
                                &member_ref,
                                Symbol::builtin(BuiltInSymbol::Text),
                                Datum::String(file.text),
                            )?;
                            OK
                        }
                        None => FAILURE,
                    }
                };
                Datum::Int(status)
            }
            "swimdeletecontents" => {
                let path = string_arg(0)
                    .zip(string_arg(1))
                    .and_then(|(folder, name)| file_path(&folder, &name));
                let status = path
                    .and_then(|path| {
                        let mut removed = false;
                        update_files(&storage_key, |files| {
                            removed = files.remove(&path).is_some();
                        })
                        .ok()
                        .filter(|_| removed)
                        .map(|_| OK)
                    })
                    .unwrap_or(FAILURE);
                Datum::Int(status)
            }
            "swimgetcontents" => {
                let Some(folder) = string_arg(0).and_then(|f| folder_path(&f)) else {
                    return Ok(alloc(Datum::Int(FAILURE)));
                };
                let files = match load_files(&storage_key) {
                    Ok(files) => files,
                    Err(_) => return Ok(alloc(Datum::Int(FAILURE))),
                };
                let names: VecDeque<DatumRef> = files
                    .into_iter()
                    .filter(|(path, _)| {
                        path.starts_with(&folder) && !path[folder.len()..].contains('/')
                    })
                    .map(|(_, file)| alloc(Datum::String(file.name)))
                    .collect();
                Datum::List(DatumType::List, names, false)
            }
            _ => {
                return Err(ScriptError::new(format!(
                    "Unsupported SW media handler {name}"
                )));
            }
        };
        Ok(alloc(result))
    }
}

fn folder_path(folder: &str) -> Option<String> {
    let normalized = folder.replace('\\', "/");
    let rest = normalized.strip_prefix(ROOT)?;
    if rest.trim_end_matches('/').is_empty()
        || rest.split('/').any(|part| part == "." || part == "..")
        || rest.contains(['\0', ':'])
    {
        return None;
    }
    Some(format!("{}{}/", ROOT, rest.trim_end_matches('/')).to_ascii_lowercase())
}

fn file_path(folder: &str, name: &str) -> Option<String> {
    if name.is_empty() || matches!(name, "." | "..") || name.contains(['/', '\\', '\0', ':']) {
        return None;
    }
    Some(format!("{}{}", folder_path(folder)?, name.to_lowercase()))
}

fn load_files(key: &str) -> Result<Files, ()> {
    match read_storage(key)? {
        Some(json) => serde_json::from_str(&json).map_err(|_| ()),
        None => Ok(Files::new()),
    }
}

fn update_files(key: &str, update: impl FnOnce(&mut Files)) -> Result<(), ()> {
    let mut files = load_files(key)?;
    update(&mut files);
    let json = serde_json::to_string(&files).map_err(|_| ())?;
    write_storage(key, &json)
}

#[cfg(target_arch = "wasm32")]
fn read_storage(key: &str) -> Result<Option<String>, ()> {
    web_sys::window()
        .ok_or(())?
        .local_storage()
        .map_err(|_| ())?
        .ok_or(())?
        .get_item(key)
        .map_err(|_| ())
}

#[cfg(target_arch = "wasm32")]
fn write_storage(key: &str, value: &str) -> Result<(), ()> {
    web_sys::window()
        .ok_or(())?
        .local_storage()
        .map_err(|_| ())?
        .ok_or(())?
        .set_item(key, value)
        .map_err(|_| ())
}

#[cfg(not(target_arch = "wasm32"))]
thread_local! {
    static NATIVE_STORAGE: std::cell::RefCell<BTreeMap<String, String>> = Default::default();
}

#[cfg(not(target_arch = "wasm32"))]
fn read_storage(key: &str) -> Result<Option<String>, ()> {
    NATIVE_STORAGE.with(|store| Ok(store.borrow().get(key).cloned()))
}

#[cfg(not(target_arch = "wasm32"))]
fn write_storage(key: &str, value: &str) -> Result<(), ()> {
    NATIVE_STORAGE.with(|store| {
        store
            .borrow_mut()
            .insert(key.to_string(), value.to_string());
    });
    Ok(())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn paths_stay_in_the_virtual_folder() {
        assert_eq!(
            file_path("swmedia:/abcd/", "Track.TXT").as_deref(),
            Some("swmedia:/abcd/track.txt")
        );
        for name in [
            "",
            ".",
            "..",
            "../track.txt",
            "C:\\track.txt",
            "folder/track.txt",
        ] {
            assert!(file_path("swmedia:/abcd/", name).is_none());
        }
        assert!(file_path("/Users/owner/", "track.txt").is_none());
        assert!(file_path("swmedia:/../", "track.txt").is_none());
    }

    #[test]
    fn text_survives_store_reload_without_newline_or_unicode_changes() {
        let key = "test:roundtrip";
        let text = "alpha\rbeta\r\ngamma\nCafé 🚗";
        update_files(key, |files| {
            files.insert(
                "swmedia:/key/track.txt".into(),
                StoredFile {
                    name: "Track.txt".into(),
                    text: text.into(),
                },
            );
        })
        .unwrap();
        let restored = load_files(key).unwrap();
        assert_eq!(restored["swmedia:/key/track.txt"].text, text);
        assert!(load_files("test:other-movie").unwrap().is_empty());
        update_files(key, |files| {
            files.remove("swmedia:/key/track.txt");
        })
        .unwrap();
        assert!(load_files(key).unwrap().is_empty());
    }

    #[test]
    fn corrupt_storage_is_not_silently_overwritten() {
        let key = "test:corrupt";
        write_storage(key, "invalid json").unwrap();
        assert!(update_files(key, |files| files.clear()).is_err());
        assert_eq!(read_storage(key).unwrap().as_deref(), Some("invalid json"));
    }
}
