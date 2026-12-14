use itertools::Itertools;

use crate::{
    director::lingo::datum::{Datum, StringChunkExpr, StringChunkSource, StringChunkType},
    player::{
        DatumRef, DirPlayer, ScriptError, cast_lib::CastMemberRef, cast_member::CastMemberType, handlers::datum_handlers::{
            cast_member::font::{HtmlStyle, StyledSpan},
            string::string_get_words,
        }, reserve_player_mut, sprite::ColorRef, symbols::{builtin::BuiltInSymbol, symbol::Symbol}
    },
};

use super::string::{string_get_items, string_get_lines};

pub struct StringChunkHandlers {}
pub struct StringChunkUtils {}

/// Convert a CHAR range (0-based, half-open) into a BYTE range suitable
/// for `String::replace_range` / direct slicing. Without this, Director's
/// `char N of t = "x"` / `delete char N of t` would panic on any text
/// containing multi-byte codepoints (umlauts, accents, Euro, smart quotes,
/// etc.) -- the call sites collected `chars().count()` as the max but then
/// passed the resulting indices into byte-indexed APIs.
///
/// Out-of-range indices clamp to the string's byte length so the caller's
/// "delete chars 100..200 of a 5-char string" still produces an empty
/// range instead of panicking.
pub(crate) fn char_range_to_byte_range(s: &str, char_start: usize, char_end: usize) -> (usize, usize) {
    if char_start >= char_end {
        // Caller already handles the "empty range" case for ranges that
        // collapse during clamping; return a valid empty slice at the
        // appropriate boundary so replace_range is still a no-op.
        let bs = s.char_indices().nth(char_start).map(|(b, _)| b).unwrap_or(s.len());
        return (bs, bs);
    }
    let mut iter = s.char_indices();
    let byte_start = iter.by_ref().nth(char_start).map(|(b, _)| b).unwrap_or(s.len());
    // We've consumed `char_start + 1` items from iter. To advance to the
    // `char_end`th codepoint, step forward `char_end - char_start - 1` more.
    let extra = char_end - char_start - 1;
    let byte_end = iter.nth(extra).map(|(b, _)| b).unwrap_or(s.len());
    (byte_start, byte_end)
}

/// The line break this text already uses. Rebuilding a line range has to put
/// the text back together with the breaks it came with: a member authored
/// with CR breaks that came back with CRLF grew by one byte per line, which
/// moved every later character and left the member's style runs describing
/// the wrong range.
fn line_break_of(text: &str) -> &'static str {
    if text.contains("\r\n") {
        "\r\n"
    } else if text.contains('\r') {
        "\r"
    } else if text.contains('\n') {
        "\n"
    } else {
        "\r"
    }
}
/// Rewrite the concatenated text of `spans` from `old_text` to `new_text`,
/// preserving the style of every run outside the changed region. The changed
/// run (found by common prefix/suffix diff) takes the style that already
/// covered its first character, so replacing one line's text keeps that line's
/// own weight instead of collapsing the member to its first run's style.
fn rewrite_span_text(spans: &[StyledSpan], old_text: &str, new_text: &str) -> Vec<StyledSpan> {
    let oc: Vec<char> = old_text.chars().collect();
    let nc: Vec<char> = new_text.chars().collect();
    let max_pre = oc.len().min(nc.len());
    let mut p = 0usize;
    while p < max_pre && oc[p] == nc[p] { p += 1; }
    let mut suf = 0usize;
    while suf < (max_pre - p) && oc[oc.len() - 1 - suf] == nc[nc.len() - 1 - suf] { suf += 1; }
    let prefix_bytes: usize = oc[..p].iter().map(|c| c.len_utf8()).sum();
    let old_suffix_start_char = oc.len() - suf;
    let suffix_start_byte: usize = oc[..old_suffix_start_char].iter().map(|c| c.len_utf8()).sum();
    let repl: String = nc[p..nc.len() - suf].iter().collect();
    // Style covering the first changed character (or the last kept run).
    let mut off = 0usize;
    let mut cut_style = spans.first().map(|s| s.style.clone()).unwrap_or_default();
    for sp in spans {
        let e = off + sp.text.len();
        if off <= prefix_bytes && prefix_bytes < e { cut_style = sp.style.clone(); break; }
        if e <= prefix_bytes { cut_style = sp.style.clone(); }
        off = e;
    }
    let mut out: Vec<StyledSpan> = Vec::new();
    // Retained prefix runs.
    off = 0;
    for sp in spans {
        let e = off + sp.text.len();
        if off < prefix_bytes {
            let take = prefix_bytes.min(e) - off;
            if take > 0 { out.push(StyledSpan { text: sp.text[..take].to_string(), style: sp.style.clone() }); }
        }
        off = e;
    }
    if !repl.is_empty() { out.push(StyledSpan { text: repl, style: cut_style }); }
    // Retained suffix runs.
    off = 0;
    for sp in spans {
        let e = off + sp.text.len();
        if e > suffix_start_byte {
            let from = suffix_start_byte.max(off) - off;
            if from < sp.text.len() { out.push(StyledSpan { text: sp.text[from..].to_string(), style: sp.style.clone() }); }
        }
        off = e;
    }
    out
}

impl StringChunkUtils {
    /// Read the source text behind a chunk, for BOTH Field and Text members
    /// (the old `.as_field().unwrap()` panicked the whole VM when a chunk of
    /// a #text member was mutated — MX 2004 movies do that routinely).
    fn source_text(
        player: &DirPlayer,
        original_str_src: &StringChunkSource,
    ) -> Result<String, ScriptError> {
        match original_str_src {
            StringChunkSource::Datum(original_str_ref) => {
                player.get_datum(original_str_ref).string_value()
            }
            StringChunkSource::Member(member_ref) => {
                let member = player
                    .movie
                    .cast_manager
                    .find_member_by_ref(&member_ref)
                    .ok_or_else(|| ScriptError::new("Chunk source member not found".to_string()))?;
                match &member.member_type {
                    crate::player::cast_member::CastMemberType::Field(f) => Ok(f.text.clone()),
                    crate::player::cast_member::CastMemberType::Text(t) => Ok(t.text.clone()),
                    _ => Err(ScriptError::new(
                        "Chunk source member is not a text member".to_string(),
                    )),
                }
            }
        }
    }

    pub fn delete(
        player: &mut DirPlayer,
        original_str_src: &StringChunkSource,
        chunk_expr: &StringChunkExpr,
    ) -> Result<(), ScriptError> {
        let new_string = {
            let original_str = Self::source_text(player, original_str_src)?;
            Self::string_by_deleting_chunk(&original_str, &chunk_expr)
        }?;
        Self::set_value(player, original_str_src, chunk_expr, new_string)?;
        Ok(())
    }

    pub fn set_contents(
        player: &mut DirPlayer,
        original_str_src: &StringChunkSource,
        chunk_expr: &StringChunkExpr,
        new_string: String,
    ) -> Result<(), ScriptError> {
        let new_string = {
            let original_str = Self::source_text(player, original_str_src)?;
            Self::string_by_putting_into_chunk(&original_str, &chunk_expr, &new_string)
        }?;
        Self::set_value(player, original_str_src, chunk_expr, new_string)?;
        Ok(())
    }

    pub fn set_value(
        player: &mut DirPlayer,
        original_str_src: &StringChunkSource,
        _chunk_expr: &StringChunkExpr,
        new_string: String,
    ) -> Result<(), ScriptError> {
        match original_str_src {
            StringChunkSource::Datum(original_str_ref) => {
                // The datum might be a StringChunk (e.g. when trim() receives t.line[ln] as argument).
                // In Director, strings are value types, so mutating a StringChunk-backed variable
                // should "materialize" it into a plain String. Replace the datum entirely.
                let datum = player.get_datum_mut(original_str_ref);
                match datum {
                    Datum::String(s) => {
                        *s = new_string;
                    }
                    _ => {
                        *datum = Datum::String(new_string);
                    }
                }
            }
            StringChunkSource::Member(member_ref) => {
                let member = &mut player
                    .movie
                    .cast_manager
                    .find_mut_member_by_ref(&member_ref)
                    .unwrap()
                    .member_type;
                match member {
                    CastMemberType::Field(field) => field.set_text_preserving_caret(new_string),
                    CastMemberType::Text(member) => {
                        // Rewriting part of a text member (a script localising
                        // one line: `member("Label").line[1] = "..."`)
                        // must update the content AND keep every other run's
                        // style. Clearing the spans fixed stale content but
                        // dropped all character styles, so a member whose first
                        // line is bold and the rest regular (a map tooltip:
                        // bold name over a plain subtitle) rendered wholly bold
                        // from the member's single fallback font_style. Diff the
                        // old and new text and rewrite only the changed run,
                        // giving it the style that region already had.
                        let old_text = member.text.clone();
                        if member.html_styled_spans.is_empty() || old_text == new_string {
                            member.set_text_preserving_caret(new_string);
                            member.text_set_at_runtime = true;
                        } else {
                            let new_spans = rewrite_span_text(&member.html_styled_spans, &old_text, &new_string);
                            member.set_text_preserving_caret(new_string);
                            member.html_styled_spans = new_spans;
                            member.text_set_at_runtime = true;
                        }
                    }
                    _ => {
                        return Err(ScriptError::new(
                            "Cannot set contents for non-text member".to_string(),
                        ))
                    }
                }
            }
        }
        Ok(())
    }

    pub fn string_by_deleting_chunk(
        string: &str,
        chunk_expr: &StringChunkExpr,
    ) -> Result<String, ScriptError> {
        match chunk_expr.chunk_type {
            StringChunkType::Char => {
                let mut new_string = string.to_owned();
                let (start, end) =
                    Self::vm_range_to_host((chunk_expr.start, chunk_expr.end), string.chars().count());
                // (start, end) are CHAR indices; replace_range wants BYTE
                // indices. Convert via char_indices so `delete char 3 of
                // "öäüß"` doesn't try to slice mid-codepoint.
                let (byte_start, byte_end) = char_range_to_byte_range(string, start, end);
                new_string.replace_range(byte_start..byte_end, "");
                Ok(new_string)
            }
            StringChunkType::Item => {
                let chunk_list = 
                    Self::resolve_chunk_list(string, chunk_expr.chunk_type.clone(), chunk_expr.item_delimiter)?;
                let (start, end) = 
                    Self::vm_range_to_host((chunk_expr.start, chunk_expr.end), chunk_list.len());

                if chunk_list.len() == 0 {
                    return Ok(string.to_owned());
                }

                let mut new_chunks = chunk_list;
                new_chunks.drain(start..end);
                let delimiter = chunk_expr.item_delimiter.to_string();
                Ok(new_chunks.join(&delimiter))
            },
            StringChunkType::Word => {
                // Delete the word(s) in place, preserving the surrounding
                // whitespace Director leaves untouched. Tokenizing and
                // rejoining with single spaces (the old approach) collapses
                // leading/interior whitespace — e.g. `delete word 1 of
                // " text \"x\""` must yield " \"x\"" (leading space kept) so a
                // following `delete char 1` can strip it. The MM custom scroll
                // bar's findSprite relies on exactly this to recover a member
                // name from a `"sprite N: type \"name\""` string.
                let ranges = super::string::word_char_ranges(string);
                let n = ranges.len();
                if n == 0 {
                    return Ok(string.to_owned());
                }
                let (start, end) = Self::vm_range_to_host((chunk_expr.start, chunk_expr.end), n);
                let start = start.min(n);
                let end = end.min(n);
                if start >= end {
                    return Ok(string.to_owned());
                }
                // Director also removes one delimiter (a whitespace run): the
                // following one if a word survives after the range, else the
                // preceding one; if no other words exist, just the content.
                let (char_start, char_end) = if end < n {
                    (ranges[start].0, ranges[end].0)
                } else if start > 0 {
                    (ranges[start - 1].1, ranges[end - 1].1)
                } else {
                    (ranges[start].0, ranges[end - 1].1)
                };
                let (byte_start, byte_end) = char_range_to_byte_range(string, char_start, char_end);
                let mut new_string = string.to_owned();
                new_string.replace_range(byte_start..byte_end, "");
                Ok(new_string)
            },
            StringChunkType::Line => {
                let chunk_list = 
                    Self::resolve_chunk_list(string, chunk_expr.chunk_type.clone(), chunk_expr.item_delimiter)?;
                let (start, end) = 
                    Self::vm_range_to_host((chunk_expr.start, chunk_expr.end), chunk_list.len());

                if chunk_list.len() == 0 {
                    return Ok(string.to_owned());
                }

                let mut new_chunks = chunk_list;
                new_chunks.drain(start..end);
                Ok(new_chunks.join(line_break_of(string)))
            },
        }
    }

    pub fn vm_range_to_host(range: (i32, i32), max_length: usize) -> (usize, usize) {
        let (start, end) = range;
        // Director's compiler uses -30000 as a sentinel for "the last element"
        // (e.g. `delete the last char of t` compiles to `delete char -30000 of t`)
        if start <= -30000 && max_length > 0 {
            let last = max_length - 1;
            return (last, max_length);
        }
        let start_index = std::cmp::max(0, start - 1) as usize;
        let end_index = if end == 0 {
            if start <= 0 {
                start_index
            } else {
                (start_index + 1) as usize
            }
        } else if end == -1 || end > max_length as i32 {
            max_length as usize
        } else {
            end as usize
        };
        let start_index = std::cmp::min(std::cmp::max(start_index, 0), max_length);
        let end_index = std::cmp::max(start_index, std::cmp::min(end_index, max_length));
        (start_index, end_index)
    }

    #[allow(dead_code)]
    fn host_range_to_vm(range: (i32, i32)) -> (i32, i32) {
        let (start, end) = range;
        (start + 1, end)
    }

    pub fn resolve_chunk_list(
        string: &str,
        chunk_type: StringChunkType,
        item_delimiter: char,
    ) -> Result<Vec<String>, ScriptError> {
        match chunk_type {
            StringChunkType::Item => Ok(string_get_items(string, item_delimiter)),
            StringChunkType::Word => {
                let words = string_get_words(string);
                Ok(words)
            }
            StringChunkType::Char => {
                let chars = string.chars().map(|c| c.to_string());
                Ok(chars.collect_vec())
            }
            StringChunkType::Line => {
                let lines = string_get_lines(string);
                Ok(lines)
            }
        }
    }

    pub fn resolve_last_chunk(
        string: &str,
        chunk_type: StringChunkType,
        item_delimiter: char,
    ) -> Result<String, ScriptError> {
        match chunk_type {
            StringChunkType::Item => {
                let items = string.split(item_delimiter).map(|x| x.to_string());
                Ok(items.last().unwrap_or("".to_string()).to_string())
            }
            StringChunkType::Word => {
                let words = string_get_words(string);
                Ok(words.last().unwrap_or(&"".to_string()).to_string())
            }
            StringChunkType::Char => Ok(string
                .chars()
                .last()
                .map(|x| x.to_string())
                .unwrap_or("".to_string())),
            StringChunkType::Line => {
                let lines = string_get_lines(string);
                Ok(lines.last().unwrap_or(&"".to_string()).to_string())
            }
        }
    }

    pub fn resolve_chunk_count(
        string: &str,
        chunk_type: StringChunkType,
        item_delimiter: char,
    ) -> Result<usize, ScriptError> {
        match chunk_type {
            StringChunkType::Item => {
                Ok(string.chars().filter(|c| item_delimiter == *c).count() + 1)
            }
            StringChunkType::Word => Ok(string_get_words(string).len()),
            StringChunkType::Char => Ok(string.chars().count()),
            StringChunkType::Line => Ok(string_get_lines(string).len()),
        }
    }

    pub fn resolve_chunk_expr_string(
        string: &str,
        chunk_expr: &StringChunkExpr,
    ) -> Result<String, ScriptError> {
        // let type_str: String = chunk_expr.chunk_type.to_owned().into();

        //warn!("-============ resolve_chunk_expr_string =============-");
        //warn!("input string: {}", string);
        //warn!("type: {}", type_str);
        //warn!("vm range ({}, {})", chunk_expr.start, chunk_expr.end);
        //warn!("host range ({}, {})", start, end);
        //warn!("delimiter: {} (len {})", chunk_expr.item_delimiter, chunk_expr.item_delimiter.len());
        //warn!("chunk list: {:?}", chunk_list);

        if string.len() == 0 {
            return Ok("".to_string());
        }

        let result = match chunk_expr.chunk_type {
            StringChunkType::Item => {
                let chunk_list = Self::resolve_chunk_list(
                    string,
                    chunk_expr.chunk_type.clone(),
                    chunk_expr.item_delimiter,
                )?;
                let (start, end) =
                    Self::vm_range_to_host((chunk_expr.start, chunk_expr.end), chunk_list.len());

                if chunk_list.len() == 0 {
                    return Ok("".to_string());
                }
                let delimiter = chunk_expr.item_delimiter.to_string();
                chunk_list[start..end].join(&delimiter)
            }
            StringChunkType::Word => {
                // Director returns the SOURCE slice spanning the selected
                // words, so whatever separated them survives verbatim —
                // RETURNs, tabs, runs of spaces. Tokenizing and rejoining with
                // a single space (the old approach) collapsed every delimiter,
                // so `msg.word[2..msg.word.count]` came back as one line with
                // the newlines turned into spaces. Same reasoning as the
                // in-place word deletion above.
                let ranges = super::string::word_char_ranges(string);
                if ranges.is_empty() {
                    return Ok("".to_string());
                }
                let (start, end) =
                    Self::vm_range_to_host((chunk_expr.start, chunk_expr.end), ranges.len());
                if start >= end {
                    return Ok("".to_string());
                }
                // vm_range_to_host clamps both ends to ranges.len(), so
                // `end - 1` is always a valid index here.
                let (byte_start, byte_end) =
                    char_range_to_byte_range(string, ranges[start].0, ranges[end - 1].1);
                string[byte_start..byte_end].to_string()
            }
            StringChunkType::Char => {
                let (start, end) =
                    Self::vm_range_to_host((chunk_expr.start, chunk_expr.end), string.chars().count());
                let chars = string.chars().skip(start).take(end - start).collect();
                chars
            }
            StringChunkType::Line => {
                let chunk_list = Self::resolve_chunk_list(
                    string,
                    chunk_expr.chunk_type.clone(),
                    chunk_expr.item_delimiter,
                )?;
                let (start, end) =
                    Self::vm_range_to_host((chunk_expr.start, chunk_expr.end), chunk_list.len());

                if chunk_list.len() == 0 {
                    return Ok("".to_string());
                }
                chunk_list[start..end].join(line_break_of(string))
            }
        };

        //warn!("result: {}", result);
        //warn!("-============  =============-");

        Ok(result)
    }

    pub fn string_by_putting_into_chunk(
        string: &str,
        chunk_expr: &StringChunkExpr,
        replace_with: &str,
    ) -> Result<String, ScriptError> {
        match chunk_expr.chunk_type {
            StringChunkType::Char => {
                let mut new_string = string.to_owned();
                let (start, end) =
                    StringChunkUtils::vm_range_to_host((chunk_expr.start, chunk_expr.end), string.chars().count());
                let (byte_start, byte_end) = char_range_to_byte_range(string, start, end);
                new_string.replace_range(byte_start..byte_end, replace_with);
                Ok(new_string)
            }
            StringChunkType::Item | StringChunkType::Word | StringChunkType::Line => {
                let chunk_list = StringChunkUtils::resolve_chunk_list(
                    string,
                    chunk_expr.chunk_type.clone(),
                    chunk_expr.item_delimiter,
                )?;
                let (start, end) = StringChunkUtils::vm_range_to_host(
                    (chunk_expr.start, chunk_expr.end),
                    chunk_list.len(),
                );

                if chunk_list.is_empty() {
                    return Ok(string.to_owned());
                }

                let mut new_chunks = chunk_list;
                new_chunks.splice(start..end, [replace_with.to_owned()]);

                let delimiter = match chunk_expr.chunk_type {
                    StringChunkType::Item => chunk_expr.item_delimiter.to_string(),
                    StringChunkType::Word => " ".to_string(),
                    StringChunkType::Line => line_break_of(string).to_string(),
                    _ => unreachable!(),
                };
                Ok(new_chunks.join(&delimiter))
            }
        }
    }

    pub fn string_by_putting_before_chunk(
        string: &str,
        chunk_expr: &StringChunkExpr,
        insert_value: &str,
    ) -> Result<String, ScriptError> {
        match chunk_expr.chunk_type {
            StringChunkType::Char => {
                let mut new_string = string.to_owned();
                let (start, _) =
                    StringChunkUtils::vm_range_to_host((chunk_expr.start, chunk_expr.end), string.chars().count());
                new_string.insert_str(start, insert_value);
                Ok(new_string)
            }
            StringChunkType::Item | StringChunkType::Word | StringChunkType::Line => {
                let chunk_list = StringChunkUtils::resolve_chunk_list(
                    string,
                    chunk_expr.chunk_type.clone(),
                    chunk_expr.item_delimiter,
                )?;
                let (start, _) = StringChunkUtils::vm_range_to_host(
                    (chunk_expr.start, chunk_expr.end),
                    chunk_list.len(),
                );

                if chunk_list.is_empty() {
                    return Ok(insert_value.to_owned());
                }

                let mut new_chunks = chunk_list;
                
                // For "put before", prepend to the chunk at the start position
                if start < new_chunks.len() {
                    new_chunks[start] = format!("{}{}", insert_value, new_chunks[start]);
                } else {
                    // Fallback: append at the end
                    if let Some(last) = new_chunks.last_mut() {
                        last.push_str(insert_value);
                    }
                }

                let delimiter = match chunk_expr.chunk_type {
                    StringChunkType::Item => chunk_expr.item_delimiter.to_string(),
                    StringChunkType::Word => " ".to_string(),
                    StringChunkType::Line => line_break_of(string).to_string(),
                    _ => unreachable!(),
                };
                Ok(new_chunks.join(&delimiter))
            }
        }
    }

    pub fn string_by_putting_after_chunk(
        string: &str,
        chunk_expr: &StringChunkExpr,
        insert_value: &str,
    ) -> Result<String, ScriptError> {
        match chunk_expr.chunk_type {
            StringChunkType::Char => {
                let mut new_string = string.to_owned();
                let (_, end) =
                    StringChunkUtils::vm_range_to_host((chunk_expr.start, chunk_expr.end), string.chars().count());
                new_string.insert_str(end, insert_value);
                Ok(new_string)
            }
            StringChunkType::Item | StringChunkType::Word | StringChunkType::Line => {
                let chunk_list = StringChunkUtils::resolve_chunk_list(
                    string,
                    chunk_expr.chunk_type.clone(),
                    chunk_expr.item_delimiter,
                )?;
                let (_start, end) = StringChunkUtils::vm_range_to_host(
                    (chunk_expr.start, chunk_expr.end),
                    chunk_list.len(),
                );

                if chunk_list.is_empty() {
                    return Ok(insert_value.to_owned());
                }

                let mut new_chunks = chunk_list;
                
                // For "put after", append to the last chunk in the range
                // rather than inserting as a new chunk
                if end > 0 && end <= new_chunks.len() {
                    new_chunks[end - 1].push_str(insert_value);
                } else {
                    // Fallback: append at the end
                    if let Some(last) = new_chunks.last_mut() {
                        last.push_str(insert_value);
                    }
                }

                let delimiter = match chunk_expr.chunk_type {
                    StringChunkType::Item => chunk_expr.item_delimiter.to_string(),
                    StringChunkType::Word => " ".to_string(),
                    StringChunkType::Line => line_break_of(string).to_string(),
                    _ => unreachable!(),
                };
                Ok(new_chunks.join(&delimiter))
            }
        }
    }
}

impl StringChunkHandlers {
    pub fn count(datum: &DatumRef, args: &Vec<DatumRef>) -> Result<DatumRef, ScriptError> {
        reserve_player_mut(|player| {
            let value = player.get_datum(datum).string_value()?;
            let operand = player.get_datum(&args[0]).symbol_value()?;
            let delimiter = player.movie.item_delimiter;
            let count = StringChunkUtils::resolve_chunk_count(
                &value,
                StringChunkType::from(operand),
                delimiter,
            )?;
            Ok(player.alloc_datum(Datum::Int(count as i32)))
        })
    }

    pub fn get_prop(datum: &DatumRef, args: &Vec<DatumRef>) -> Result<DatumRef, ScriptError> {
        Self::get_prop_inner(datum, args, false)
    }

    pub fn get_prop_ref(datum: &DatumRef, args: &Vec<DatumRef>) -> Result<DatumRef, ScriptError> {
        Self::get_prop_inner(datum, args, true)
    }

    fn get_prop_inner(datum: &DatumRef, args: &Vec<DatumRef>, as_ref: bool) -> Result<DatumRef, ScriptError> {
        let datum = datum.clone();
        reserve_player_mut(|player| {
            let datum_val = player.get_datum(&datum);
            let parent_str = datum_val.string_value()?;
            let prop_name = player.get_datum(&args[0]).symbol_value()?;
            let start = player.get_datum(&args[1]).int_value()?;
            let end = if args.len() > 2 {
                player.get_datum(&args[2]).int_value()?
            } else {
                start
            };
            let chunk_expr = StringChunkExpr {
                chunk_type: StringChunkType::from(prop_name),
                start,
                end,
                item_delimiter: player.movie.item_delimiter,
            };

            let str_value =
                StringChunkUtils::resolve_chunk_expr_string(&parent_str, &chunk_expr)?;
            if as_ref {
                // Nested chunks must chain via `StringChunkSource::Datum` so the
                // outer operation (e.g. `.line[n]`) is preserved. Using the outer
                // chunk's own source flattens the chain, losing context —
                // `listmember.line[35].item[1]` would then resolve to item 1 of
                // the *full* text, not of line 35. Coke Studios' per-line colour
                // on the roomlist requires the chain to be preserved so each
                // line's item picks up the right character range.
                Ok(player.alloc_datum(Datum::StringChunk(
                    StringChunkSource::Datum(datum.clone()),
                    chunk_expr,
                    str_value,
                )))
            } else {
                Ok(player.alloc_datum(Datum::String(str_value)))
            }
        })
    }

    /// Resolve the character range (start inclusive, end exclusive) that
    /// `chunk_expr` selects from `text`. Used by styled-span chunk setters.
    pub fn resolve_chunk_char_range(
        text: &str,
        chunk_expr: &StringChunkExpr,
    ) -> (usize, usize) {
        let total_chars = text.chars().count();
        match chunk_expr.chunk_type {
            StringChunkType::Char => {
                StringChunkUtils::vm_range_to_host((chunk_expr.start, chunk_expr.end), total_chars)
            }
            StringChunkType::Item => {
                resolve_delimited_char_range_single(
                    text,
                    chunk_expr.item_delimiter,
                    chunk_expr.start,
                    chunk_expr.end,
                )
            }
            StringChunkType::Word => resolve_word_char_range(text, chunk_expr.start, chunk_expr.end),
            StringChunkType::Line => resolve_line_char_range(text, chunk_expr.start, chunk_expr.end),
        }
    }

    /// Walk the nested-chunk chain from `datum_ref` back to the originating
    /// `Member`, accumulating the cumulative character range so styled-span
    /// setters know which slice of the member's text to retouch.
    ///
    /// Returns `(member_ref, char_start, char_end)` where the range is in the
    /// member's full text and uses character indices (not bytes).
    pub fn walk_chunk_to_member_range(
        player: &DirPlayer,
        datum_ref: &DatumRef,
    ) -> Option<(CastMemberRef, usize, usize)> {
        // Collect the chunk chain outermost-last by walking the source chain
        // inward: the datum itself holds the innermost expr, its source holds
        // the next, and so on until we hit a Member.
        let mut chain: Vec<StringChunkExpr> = Vec::new();
        let mut current_ref = datum_ref.clone();
        let member_ref;
        loop {
            let datum = player.get_datum(&current_ref);
            match datum {
                Datum::StringChunk(source, expr, _) => {
                    chain.push(expr.clone());
                    match source {
                        StringChunkSource::Member(mref) => {
                            member_ref = mref.clone();
                            break;
                        }
                        StringChunkSource::Datum(parent_ref) => {
                            current_ref = parent_ref.clone();
                        }
                    }
                }
                _ => return None,
            }
        }

        let member = player.movie.cast_manager.find_member_by_ref(&member_ref)?;
        let text = match &member.member_type {
            CastMemberType::Text(t) => t.text.clone(),
            CastMemberType::Field(f) => f.text.clone(),
            _ => return None,
        };

        // Apply chunks outermost → innermost to narrow the range inside the
        // full member text.
        let mut range_start = 0usize;
        let mut range_end = text.chars().count();
        for expr in chain.into_iter().rev() {
            let slice: String = text
                .chars()
                .skip(range_start)
                .take(range_end - range_start)
                .collect();
            let (s, e) = Self::resolve_chunk_char_range(&slice, &expr);
            range_end = range_start + e;
            range_start += s;
        }
        Some((member_ref, range_start, range_end))
    }

    /// Split `html_styled_spans` at the boundaries [start, end) and apply
    /// `modifier` to the style of the segment inside. Existing spans outside
    /// the range are preserved; spans that straddle a boundary are split so
    /// the boundary pixels don't inherit the new style.
    pub fn apply_styled_span_range<F: FnMut(&mut HtmlStyle)>(
        full_text: &str,
        spans: &mut Vec<StyledSpan>,
        start: usize,
        end: usize,
        default_style: HtmlStyle,
        mut modifier: F,
    ) {
        if start >= end {
            return;
        }
        // Seed with a single span covering the full text when nothing is set
        // yet, otherwise we'd have nowhere to split.
        if spans.is_empty() {
            spans.push(StyledSpan {
                text: full_text.to_string(),
                style: default_style,
            });
        }

        let mut new_spans: Vec<StyledSpan> = Vec::new();
        let mut char_pos = 0usize;
        for span in spans.drain(..) {
            let span_len = span.text.chars().count();
            if span_len == 0 {
                new_spans.push(span);
                continue;
            }
            let span_end = char_pos + span_len;

            if span_end <= start || char_pos >= end {
                new_spans.push(span);
                char_pos = span_end;
                continue;
            }

            // Partition this span into up-to-three pieces.
            let local_start = start.saturating_sub(char_pos).min(span_len);
            let local_end = end.saturating_sub(char_pos).min(span_len);
            let chars: Vec<char> = span.text.chars().collect();

            if local_start > 0 {
                let before: String = chars[..local_start].iter().collect();
                new_spans.push(StyledSpan {
                    text: before,
                    style: span.style.clone(),
                });
            }
            if local_end > local_start {
                let inside: String = chars[local_start..local_end].iter().collect();
                let mut new_style = span.style.clone();
                modifier(&mut new_style);
                new_spans.push(StyledSpan {
                    text: inside,
                    style: new_style,
                });
            }
            if local_end < span_len {
                let after: String = chars[local_end..].iter().collect();
                new_spans.push(StyledSpan {
                    text: after,
                    style: span.style.clone(),
                });
            }

            char_pos = span_end;
        }
        *spans = new_spans;
    }

    fn is_chunk_symbol(datum_ref: &DatumRef) -> bool {
        crate::player::reserve_player_ref(|player| {
            let name = player.get_datum(datum_ref).string_value().unwrap_or_default();
            matches!(
                name.to_ascii_lowercase().as_str(),
                "char" | "chars" | "word" | "words" | "line" | "lines" | "item" | "items"
            )
        })
    }

    /// `chunk.word[a..b] = v` compiles to setProp(chunk, #word, a, b, v):
    /// put v into that part of the chunk's text, then the chunk back into
    /// its source. Before this the write was dropped as an unknown property.
    pub fn set_nested_chunk(datum: &DatumRef, args: &Vec<DatumRef>) -> Result<DatumRef, ScriptError> {
        reserve_player_mut(|player| {
            let (source, outer, text) = player.get_datum(datum).to_string_chunk()?;
            let (source, outer, text) = (source.clone(), outer.clone(), text.to_owned());
            let kind = player.get_datum(&args[0]).symbol_value()?;
            let first = player.get_datum(&args[1]).int_value()?;
            let (last, value_ref) = if args.len() >= 4 {
                (player.get_datum(&args[2]).int_value()?, &args[3])
            } else {
                (first, &args[2])
            };
            let replacement = player.get_datum(value_ref).string_value()?;
            let inner = StringChunkExpr {
                chunk_type: StringChunkType::from(kind),
                start: first,
                end: last,
                item_delimiter: player.movie.item_delimiter,
            };
            let new_text = StringChunkUtils::string_by_putting_into_chunk(&text, &inner, &replacement)?;
            StringChunkUtils::set_contents(player, &source, &outer, new_text)?;
            Ok(DatumRef::Void)
        })
    }

    pub fn set_prop(
        player: &mut DirPlayer,
        datum_ref: &DatumRef,
        prop: Symbol,
        value_ref: &DatumRef,
    ) -> Result<(), ScriptError> {
        match prop.as_lower_str() {
            // All per-run style props target ONLY the chunk's character range
            // (via apply_styled_span_range). fontSize previously set the whole
            // member + every span, so `member.line[2].fontSize = 18` blew the
            // size up for the entire member — spectral-wizard's help_text set
            // its body to 14 then only line 2 (the "> Story" header) to 18, but
            // the whole body rendered at 18.
            "font" | "fontstyle" | "color" | "hyperlink" | "fontsize" => {
                return Self::set_chunk_style_prop(player, datum_ref, prop, value_ref);
            }
            // `chunk.setProp(#text, s)` / `chunk.text = s` — replace the
            // chunk's contents, same semantics as `put s into <chunk>`.
            // A Director MX 2004 movie rewrites per-line template text this way;
            // the previous warn-and-ignore fallback left original/template
            // words visible in the rendered story text.
            "text" => {
                let (source, chunk_expr, ..) = player.get_datum(datum_ref).to_string_chunk()?;
                let source = source.clone();
                let chunk_expr = chunk_expr.clone();
                let new_str = player.get_datum(value_ref).string_value()?;
                return StringChunkUtils::set_contents(player, &source, &chunk_expr, new_str);
            }
            "charspacing" => {
                // Update the source member's char_spacing
                // Walk the source chain to find the originating member
                let new_val = player.get_datum(value_ref).int_value()?;
                let datum = player.get_datum(datum_ref).clone();
                if let Datum::StringChunk(source, _, _) = datum {
                    let mut current_source = source;
                    loop {
                        match current_source {
                            StringChunkSource::Member(member_ref) => {
                                if let Some(member) = player.movie.cast_manager.find_member_by_ref_mut(&member_ref) {
                                    if let CastMemberType::Text(ref mut text) = member.member_type {
                                        text.char_spacing = new_val;
                                        for span in text.html_styled_spans.iter_mut() {
                                            span.style.char_spacing = new_val;
                                        }
                                    }
                                }
                                break;
                            }
                            StringChunkSource::Datum(ref source_datum_ref) => {
                                let source_datum = player.get_datum(source_datum_ref).clone();
                                if let Datum::StringChunk(inner_source, _, _) = source_datum {
                                    current_source = inner_source;
                                } else {
                                    break;
                                }
                            }
                        }
                    }
                }
            }
            _ => {
                // Unknown chunk property: warn-and-continue instead of erroring.
                // A ScriptError here reaches on_script_error which stops the
                // whole movie; a missed style tweak is strictly less damage.
                log::warn!("Ignoring set of unknown property {prop} for string chunk datum");
            }
        }
        Ok(())
    }

    /// Apply a font / fontStyle / color change to a nested string-chunk datum
    /// by splitting the source member's `html_styled_spans` at the chunk
    /// boundaries. Used by Coke Studios for per-line colour + bold/underline
    /// on the roomlist audition rows; without it the whole member's style
    /// would change (or worse, nothing would happen).
    fn set_chunk_style_prop(
        player: &mut DirPlayer,
        datum_ref: &DatumRef,
        prop: Symbol,
        value_ref: &DatumRef,
    ) -> Result<(), ScriptError> {
        // Resolve the chunk range up-front (read-only borrows) before taking
        // the mutable borrow on the target member.
        let resolved = Self::walk_chunk_to_member_range(player, datum_ref);
        let Some((member_ref, start, end)) = resolved else { return Ok(()); };
        if start >= end {
            return Ok(());
        }

        // Build the style modifier from the incoming value.
        enum StyleChange {
            Font(String),
            FontSize(i32),
            /// `None` leaves that flag as the chunk has it.
            FontStyle { bold: Option<bool>, italic: Option<bool>, underline: Option<bool> },
            Color(u32),
            /// Director chapter 15 `hyperlink` — per-character link target
            /// stored on `HtmlStyle.hyperlink`. Setting empty string clears.
            Hyperlink(String),
        }
        let value_datum = player.get_datum(value_ref).clone();
        let change = match prop.as_lower_str() {
            "font" => StyleChange::Font(value_datum.string_value()?),
            "fontsize" => StyleChange::FontSize(value_datum.int_value()?),
            "hyperlink" => StyleChange::Hyperlink(value_datum.string_value().unwrap_or_default()),
            "fontstyle" => {
                // Director accepts either a single symbol (#bold) or a list
                // of symbols ([#bold, #underline]). #plain resets the style.
                let mut bold = None;
                let mut italic = None;
                let mut underline = None;
                let symbols: Vec<Symbol> = match &value_datum {
                    Datum::Symbol(s) => vec![s.clone()],
                    Datum::List(_, items, _) => {
                        let mut out = Vec::new();
                        for item_ref in items.iter() {
                            if let Datum::Symbol(s) = player.get_datum(item_ref) {
                                out.push(s.clone());
                            }
                        }
                        out
                    }
                    _ => Vec::new(),
                };
                // On a chunk, only the first entry of the list takes effect,
                // and it is added to the styles the chunk already has; #plain
                // clears them. Measured on the projector: a word given
                // [#italic, #bold] draws italic at regular weight, the first
                // character of a bold member given [#underline, #bold] stays
                // bold and gains the underline, and a word given [#bold]
                // alone is bold.
                for s in symbols.iter().take(1) {
                    match s.into_builtin() {
                        Some(BuiltInSymbol::Bold) => bold = Some(true),
                        Some(BuiltInSymbol::Italic) => italic = Some(true),
                        Some(BuiltInSymbol::Underline) => underline = Some(true),
                        Some(BuiltInSymbol::Plain) => {
                            bold = Some(false);
                            italic = Some(false);
                            underline = Some(false);
                        }
                        _ => {}
                    }
                }
                StyleChange::FontStyle { bold, italic, underline }
            }
            "color" => {
                let color_ref = value_datum.to_color_ref()?.to_owned();
                let rgb = match color_ref {
                    ColorRef::Rgb(r, g, b) => {
                        ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
                    }
                    ColorRef::PaletteIndex(_) => {
                        // Resolve palette index to RGB using the system palette
                        // so styled-span color (which is a plain u32 RGB) ends
                        // up matching what the renderer would draw.
                        let palettes = player.movie.cast_manager.palettes();
                        let bitmap_palette = crate::player::bitmap::bitmap::PaletteRef::BuiltIn(
                            crate::player::bitmap::bitmap::get_system_default_palette(),
                        );
                        let (r, g, b) = crate::player::bitmap::bitmap::resolve_color_ref(
                            &palettes, &color_ref, &bitmap_palette, 8,
                        );
                        ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
                    }
                };
                StyleChange::Color(rgb)
            }
            _ => return Ok(()),
        };

        // Now mutate the target member.
        let Some(member) = player.movie.cast_manager.find_member_by_ref_mut(&member_ref) else {
            return Ok(());
        };
        let mem_name = member.name.clone();
        match &mut member.member_type {
            CastMemberType::Text(text) => {
                let full_text = text.text.clone();
                let default_style = HtmlStyle {
                    font_face: if text.font.is_empty() { None } else { Some(text.font.clone()) },
                    font_size: if text.font_size > 0 { Some(text.font_size as i32) } else { None },
                    bold: text.font_style.iter().any(|s| *s == BuiltInSymbol::Bold),
                    italic: text.font_style.iter().any(|s| *s == BuiltInSymbol::Italic),
                    underline: text.font_style.iter().any(|s| *s == BuiltInSymbol::Underline),
                    ..HtmlStyle::default()
                };
                Self::apply_styled_span_range(
                    &full_text,
                    &mut text.html_styled_spans,
                    start,
                    end,
                    default_style,
                    |style| match &change {
                        StyleChange::Font(f) => style.font_face = Some(f.clone()),
                        StyleChange::FontSize(sz) => style.font_size = Some(*sz),
                        StyleChange::FontStyle { bold, italic, underline } => {
                            if let Some(b) = bold { style.bold = *b; }
                            if let Some(i) = italic { style.italic = *i; }
                            if let Some(u) = underline { style.underline = *u; }
                        }
                        StyleChange::Color(rgb) => style.color = Some(*rgb),
                        StyleChange::Hyperlink(link) => {
                            style.hyperlink = if link.is_empty() { None } else { Some(link.clone()) };
                        }
                    },
                );
                let _ = mem_name;
            }
            CastMemberType::Field(field) => {
                // FieldMember has no per-char style storage (just one string
                // of font_style for the whole member), so a chunk-level font/
                // fontStyle write on a field applies to the entire field. This
                // matches Director's own fallback for fields that don't track
                // styled runs.
                match &change {
                    StyleChange::Font(f) => field.font = f.clone(),
                    // FieldMember has a single member-wide font size (no per-run
                    // styled spans), so a chunk fontSize write falls back to the
                    // whole member — matches Director's field behaviour.
                    StyleChange::FontSize(sz) => field.font_size = (*sz).max(0) as u16,
                    StyleChange::FontStyle { bold, italic, underline } => {
                        let had = field.font_style.to_lowercase();
                        let mut parts: Vec<&str> = Vec::new();
                        if bold.unwrap_or(had.contains("bold")) { parts.push("bold"); }
                        if italic.unwrap_or(had.contains("italic")) { parts.push("italic"); }
                        if underline.unwrap_or(had.contains("underline")) { parts.push("underline"); }
                        field.font_style = if parts.is_empty() { "plain".to_string() } else { parts.join(",") };
                    }
                    StyleChange::Color(rgb) => {
                        let r = ((*rgb >> 16) & 0xFF) as u8;
                        let g = ((*rgb >> 8) & 0xFF) as u8;
                        let b = (*rgb & 0xFF) as u8;
                        field.fore_color = Some(ColorRef::Rgb(r, g, b));
                    }
                    // FieldMember has no per-char hyperlink storage; silently
                    // accept the write (Director's behaviour matches — the
                    // hyperlink shows up in `member.hyperlinks` only on text
                    // members, not fields).
                    StyleChange::Hyperlink(_) => {}
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn delete(datum: &DatumRef, _: &Vec<DatumRef>) -> Result<DatumRef, ScriptError> {
        reserve_player_mut(|player| {
            let (original_str_ref, chunk_expr, ..) = player.get_datum(datum).to_string_chunk()?;
            StringChunkUtils::delete(player, &original_str_ref.clone(), &chunk_expr.clone())?;
            Ok(DatumRef::Void)
        })
    }

    /// `put expression before chunkExpression` — Director 11.5 Scripting
    /// Dictionary, `put...before`: "inserts the resulting string before a
    /// specified chunk in a container, WITHOUT replacing the container's
    /// contents". Its example is
    ///   put "fox dog cat" into animalList
    ///   put "elk " before word 2 of animalList   -- "fox elk dog cat"
    ///
    /// Implemented as a replace of the chunk with (new ++ existing), so the
    /// surrounding text and the chunk itself both survive — the same splice
    /// `setContents` performs, just with the original chunk text preserved.
    /// AreaZero's `[M] String Evaluator` builds its substitutions this way.
    fn set_contents_before(datum: &DatumRef, args: &Vec<DatumRef>) -> Result<DatumRef, ScriptError> {
        Self::set_contents_relative(datum, args, true)
    }

    /// `put expression after chunkExpression` — the mirror of `put...before`
    /// (same dictionary section, `put...after`): insert after the chunk,
    /// leaving the container's other contents intact.
    fn set_contents_after(datum: &DatumRef, args: &Vec<DatumRef>) -> Result<DatumRef, ScriptError> {
        Self::set_contents_relative(datum, args, false)
    }

    fn set_contents_relative(
        datum: &DatumRef,
        args: &Vec<DatumRef>,
        before: bool,
    ) -> Result<DatumRef, ScriptError> {
        reserve_player_mut(|player| {
            let (original_str_ref, chunk_expr, ..) = player.get_datum(datum).to_string_chunk()?;
            // The chunk's CURRENT text — `StringChunk::string_value` resolves it.
            let existing = player.get_datum(datum).string_value()?;
            let insert = player.get_datum(&args[0]).string_value()?;
            let new_str = if before {
                format!("{}{}", insert, existing)
            } else {
                format!("{}{}", existing, insert)
            };
            StringChunkUtils::set_contents(
                player,
                &original_str_ref.clone(),
                &chunk_expr.clone(),
                new_str,
            )?;
            Ok(DatumRef::Void)
        })
    }

    fn set_contents(datum: &DatumRef, args: &Vec<DatumRef>) -> Result<DatumRef, ScriptError> {
        reserve_player_mut(|player| {
            let (original_str_ref, chunk_expr, ..) = player.get_datum(datum).to_string_chunk()?;
            let new_str = player.get_datum(&args[0]).string_value()?;
            StringChunkUtils::set_contents(
                player,
                &original_str_ref.clone(),
                &chunk_expr.clone(),
                new_str,
            )?;
            Ok(DatumRef::Void)
        })
    }

    /// `hilite fieldChunkExpression` / `chunk.hilite()` — Director command
    /// that selects (highlights) the chunk's character range inside the
    /// originating field/text member. Maps to setting the member's
    /// sel_start / sel_end so the renderer can paint the selection band.
    /// Director 11.5 Scripting Dictionary p.411: "highlights (selects) in
    /// the field sprite the specified chunk".
    fn hilite(datum: &DatumRef, _args: &Vec<DatumRef>) -> Result<DatumRef, ScriptError> {
        reserve_player_mut(|player| {
            if let Some((member_ref, start, end)) =
                StringChunkHandlers::walk_chunk_to_member_range(player, datum)
            {
                if let Some(member) = player.movie.cast_manager.find_mut_member_by_ref(&member_ref) {
                    match &mut member.member_type {
                        CastMemberType::Field(f) => {
                            f.sel_start = start as i32;
                            f.sel_end = end as i32;
                        }
                        CastMemberType::Text(t) => {
                            t.sel_start = start as i32;
                            t.sel_end = end as i32;
                        }
                        _ => {}
                    }
                }
            }
            Ok(DatumRef::Void)
        })
    }

    pub fn call(
        datum: &DatumRef,
        handler_name: Symbol,
        args: &Vec<DatumRef>,
    ) -> Result<DatumRef, ScriptError> {
        match handler_name.into_builtin() {
            Some(BuiltInSymbol::Count) => Self::count(datum, args),
            // Chunk-typed nested access (`member.line[o].char[1..x]`) is
            // ALWAYS routed through get_prop_ref so the returned datum is
            // a StringChunk — chained property reads like
            // `member.line[o].char[1..x].font` can then walk the chunk
            // chain back to the source member's styled spans. If we used
            // get_prop here it would resolve to a plain String, and the
            // `.font` access then errors with "Invalid string built-in
            // property font" (Fugue No.4 Cues#AdvanceScroll trips this).
            Some(BuiltInSymbol::GetProp) => {
                let prop_name = reserve_player_mut(|player| {
                    Ok::<String, ScriptError>(
                        player.get_datum(&args[0]).string_value().unwrap_or_default()
                    )
                })?;
                let is_chunk_typed = matches!(
                    prop_name.to_ascii_lowercase().as_str(),
                    "char" | "chars" | "word" | "words" | "line" | "lines" | "item" | "items"
                );
                if is_chunk_typed {
                    Self::get_prop_ref(datum, args)
                } else {
                    Self::get_prop(datum, args)
                }
            }
            Some(BuiltInSymbol::GetPropRef) => Self::get_prop_ref(datum, args),
            // Explicit `setProp(chunk, #prop, value)` handler-call form.
            // The dot-syntax path (`chunk.color = v`) already routes through
            // script.rs::set_obj_prop -> Self::set_prop; this wires the same
            // implementation into the generic handler-call dispatch, which
            // a Director MX 2004 movie hits on startup.
            Some(BuiltInSymbol::SetProp) => {
                if args.len() < 2 {
                    return Err(ScriptError::new(
                        "setProp requires 2 arguments for string chunk datum".to_string(),
                    ));
                }
                if args.len() >= 3 && Self::is_chunk_symbol(&args[0]) {
                    return Self::set_nested_chunk(datum, args);
                }
                let datum = datum.clone();
                let prop_ref = args[0].clone();
                let value_ref = args[1].clone();
                reserve_player_mut(|player| {
                    let prop_name = player.get_datum(&prop_ref).string_value()?;
                    Self::set_prop(player, &datum, Symbol::from_str(&prop_name), &value_ref)?;
                    Ok(DatumRef::Void)
                })
            }
            Some(BuiltInSymbol::Delete) => Self::delete(datum, args),
            Some(BuiltInSymbol::SetContents) => Self::set_contents(datum, args),
            Some(BuiltInSymbol::SetContentsBefore) => Self::set_contents_before(datum, args),
            Some(BuiltInSymbol::SetContentsAfter) => Self::set_contents_after(datum, args),
            Some(BuiltInSymbol::Hilite) => Self::hilite(datum, args),
            // `chunk[N]` — index access. Director treats this as the Nth
            // character of the chunk's text (1-based). Movies that wrap a
            // field lookup in `value(...)` and then `[1]` to grab the
            // first element fall through here when our chain-preserving
            // chunk machinery returns a StringChunk where the script
            // expected a String.
            Some(BuiltInSymbol::GetAt) => {
                if args.is_empty() {
                    return Err(ScriptError::new("getAt requires 1 argument".to_string()));
                }
                let idx_ref = args[0].clone();
                let datum = datum.clone();
                reserve_player_mut(|player| {
                    let s = player.get_datum(&datum).string_value()?;
                    let idx = player.get_datum(&idx_ref).int_value()?;
                    if idx < 1 {
                        return Ok(player.alloc_datum(Datum::String(String::new())));
                    }
                    let ch = s.chars().nth((idx - 1) as usize).map(|c| c.to_string());
                    Ok(player.alloc_datum(Datum::String(ch.unwrap_or_default())))
                })
            }
            _ => Err(ScriptError::new(format!(
                "No handler {handler_name} for string chunk datum"
            ))),
        }
    }
}

/// Convert a 1-based inclusive VM index range into the character-index range
/// `[start, end)` of the Nth..Mth segment in `text`, where segments are
/// delimited by a single `delim` character (used for item chunks). If the
/// requested index is out of bounds an empty range at the text's end is
/// returned so callers can safely pass it to `apply_styled_span_range` without
/// corrupting unrelated text.
fn resolve_delimited_char_range_single(
    text: &str,
    delim: char,
    start: i32,
    end: i32,
) -> (usize, usize) {
    // Build segment starts/ends as char indices by walking the text once.
    let mut segments: Vec<(usize, usize)> = Vec::new();
    let mut seg_start = 0usize;
    let mut idx = 0usize;
    for ch in text.chars() {
        if ch == delim {
            segments.push((seg_start, idx));
            seg_start = idx + 1;
        }
        idx += 1;
    }
    segments.push((seg_start, idx));
    let total_chars = idx;
    if segments.is_empty() {
        return (total_chars, total_chars);
    }
    let (s, e) = StringChunkUtils::vm_range_to_host((start, end), segments.len());
    if s >= segments.len() {
        return (total_chars, total_chars);
    }
    let range_start = segments[s].0;
    let range_end = segments[e.saturating_sub(1).min(segments.len() - 1)].1;
    if e <= s {
        (range_start, range_start)
    } else {
        (range_start, range_end)
    }
}

/// Line-chunk char range. Mirrors `string_get_lines`: detects a single line
/// break style per text (\r\n, \n, or \r). Returns the char range that would
/// be selected by `line[start..end]` in Director semantics.
fn resolve_line_char_range(text: &str, start: i32, end: i32) -> (usize, usize) {
    let total_chars = text.chars().count();
    if text.is_empty() {
        return (0, 0);
    }
    let contains_crlf = text.contains("\r\n");
    let contains_lf = !contains_crlf && text.contains('\n');
    // contains_cr true when neither of the above match
    let mut segments: Vec<(usize, usize)> = Vec::new();
    let mut seg_start = 0usize;
    let mut idx = 0usize;
    let mut prev_was_cr = false;
    for ch in text.chars() {
        let is_break = if contains_crlf {
            // Treat \r\n as a single break: end the line on \r, then skip \n.
            if prev_was_cr && ch == '\n' {
                seg_start = idx + 1;
                prev_was_cr = false;
                idx += 1;
                continue;
            }
            prev_was_cr = ch == '\r';
            ch == '\r'
        } else if contains_lf {
            ch == '\n'
        } else {
            ch == '\r'
        };
        if is_break {
            segments.push((seg_start, idx));
            seg_start = idx + 1;
        }
        idx += 1;
    }
    segments.push((seg_start, idx));
    if segments.is_empty() {
        return (total_chars, total_chars);
    }
    let (s, e) = StringChunkUtils::vm_range_to_host((start, end), segments.len());
    if s >= segments.len() {
        return (total_chars, total_chars);
    }
    let range_start = segments[s].0;
    let range_end = segments[e.saturating_sub(1).min(segments.len() - 1)].1;
    if e <= s {
        (range_start, range_start)
    } else {
        (range_start, range_end)
    }
}

/// Word-chunk char range. Words are runs of non-whitespace (matches
/// `string_get_words` which splits on Director whitespace).
fn resolve_word_char_range(text: &str, start: i32, end: i32) -> (usize, usize) {
    let is_ws = |c: char| c.is_ascii_control() || c.is_ascii_whitespace();
    let mut segments: Vec<(usize, usize)> = Vec::new();
    let mut seg_start: Option<usize> = None;
    let mut idx = 0usize;
    for ch in text.chars() {
        if is_ws(ch) {
            if let Some(s) = seg_start.take() {
                segments.push((s, idx));
            }
        } else if seg_start.is_none() {
            seg_start = Some(idx);
        }
        idx += 1;
    }
    if let Some(s) = seg_start {
        segments.push((s, idx));
    }
    let total_chars = idx;
    if segments.is_empty() {
        return (total_chars, total_chars);
    }
    let (s, e) = StringChunkUtils::vm_range_to_host((start, end), segments.len());
    if s >= segments.len() {
        return (total_chars, total_chars);
    }
    let range_start = segments[s].0;
    let range_end = segments[e.saturating_sub(1).min(segments.len() - 1)].1;
    if e <= s {
        (range_start, range_start)
    } else {
        (range_start, range_end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::lingo::datum::{StringChunkExpr, StringChunkType};

    fn del_word(s: &str, start: i32, end: i32) -> String {
        let expr = StringChunkExpr {
            chunk_type: StringChunkType::Word,
            start,
            end,
            item_delimiter: ',',
        };
        StringChunkUtils::string_by_deleting_chunk(s, &expr).unwrap()
    }

    fn get_words(s: &str, start: i32, end: i32) -> String {
        let expr = StringChunkExpr {
            chunk_type: StringChunkType::Word,
            start,
            end,
            item_delimiter: ',',
        };
        StringChunkUtils::resolve_chunk_expr_string(s, &expr).unwrap()
    }

    fn spans(v: &[(&str, bool)]) -> Vec<StyledSpan> {
        v.iter()
            .map(|(t, b)| {
                let mut style = crate::player::handlers::datum_handlers::cast_member::font::HtmlStyle::default();
                style.bold = *b;
                StyledSpan { text: t.to_string(), style }
            })
            .collect()
    }

    fn runs(v: &[StyledSpan]) -> Vec<(String, bool)> {
        let mut out: Vec<(String, bool)> = Vec::new();
        for sp in v {
            match out.last_mut() {
                Some(last) if last.1 == sp.style.bold => last.0.push_str(&sp.text),
                _ => out.push((sp.text.clone(), sp.style.bold)),
            }
        }
        out
    }

    #[test]
    fn line_write_keeps_the_break_style() {
        // Rebuilding the text has to reuse the break the member came with.
        // Returning CRLF for a CR member added a byte per line, so the style
        // runs (which keep the original text) described the wrong range and
        // the weight of a later line came out wrong.
        let expr = StringChunkExpr {
            chunk_type: StringChunkType::Line,
            start: 1,
            end: 1,
            item_delimiter: ',',
        };
        for (text, want) in [
            ("one\rtwo\rthree", "ONE\rtwo\rthree"),
            ("one\r\ntwo", "ONE\r\ntwo"),
            ("one\ntwo", "ONE\ntwo"),
        ] {
            assert_eq!(
                StringChunkUtils::string_by_putting_into_chunk(text, &expr, "ONE").unwrap(),
                want
            );
        }
    }

    #[test]
    fn span_rewrite_keeps_every_character() {
        // The rewrite must always hand back exactly the new text. When it
        // did not, the spans drifted shorter than the member's text and the
        // next write found nothing to keep, so the member fell back to its
        // member-wide style: a tooltip whose name alone is bold went wholly
        // bold once the map updated its progress line.
        let mut v = spans(&[("The north tower", true), ("\r(fractions and decimals)\r0/6", false)]);
        let mut text = "The north tower\r(fractions and decimals)\r0/6".to_string();
        for next in [
            "Nordt\u{e5}rnet\r(fractions and decimals)\r0/6",
            "Nordt\u{e5}rnet\r(br\u{f8}ker og decimaltal)\r0/6",
            "Nordt\u{e5}rnet\r(br\u{f8}ker og decimaltal)\r0/6",
            "Nordt\u{e5}rnet\r(br\u{f8}ker og decimaltal)\r3/6",
            "Nordt\u{e5}rnet\r(br\u{f8}ker og decimaltal)\r3/6",
        ] {
            v = rewrite_span_text(&v, &text, next);
            text = next.to_string();
            let joined: String = v.iter().map(|s| s.text.as_str()).collect();
            assert_eq!(joined, text, "spans must spell out the member's text");
            assert_eq!(runs(&v)[0].1, true, "the name stays bold");
            assert_eq!(runs(&v).len(), 2, "name bold, the rest regular");
        }
    }

    #[test]
    fn line_write_keeps_the_other_lines_weight() {
        // A map tooltip: bold name, regular subtitle and progress. The
        // localisation rewrites line 1 and then line 2; both writes must
        // leave the regular lines regular.
        let name_da = "Nordt\u{e5}rnet";
        let mut v = spans(&[("The north tower", true), ("\r(fractions and decimals)\r0/6", false)]);
        let mut text = "The north tower\r(fractions and decimals)\r0/6".to_string();

        let next = format!("{}\r(fractions and decimals)\r0/6", name_da);
        v = rewrite_span_text(&v, &text, &next);
        text = next;
        assert_eq!(
            runs(&v),
            vec![
                (name_da.to_string(), true),
                ("\r(fractions and decimals)\r0/6".to_string(), false),
            ]
        );

        let next = format!("{}\r(br\u{f8}ker og decimaltal)\r0/6", name_da);
        v = rewrite_span_text(&v, &text, &next);
        assert_eq!(
            runs(&v),
            vec![
                (name_da.to_string(), true),
                ("\r(br\u{f8}ker og decimaltal)\r0/6".to_string(), false),
            ]
        );
    }

    #[test]
    fn word_range_preserves_original_delimiters() {
        // `tMessage.word[2..tMessage.word.count]` — the returns between words
        // must survive; joining tokens with " " turned the message body into
        // a single line.
        assert_eq!(get_words("cmd body\rline two\rline three", 2, -1), "body\rline two\rline three");
        assert_eq!(get_words("a\r\nb\tc", 1, 3), "a\r\nb\tc");
        // Leading/trailing whitespace outside the range is NOT included.
        assert_eq!(get_words("  a   b  ", 1, 2), "a   b");
        assert_eq!(get_words("  a   b  ", 2, 0), "b");
        // Multi-byte content slices on codepoint boundaries.
        assert_eq!(get_words("héllo\rwörld", 1, 2), "héllo\rwörld");
        assert_eq!(get_words("héllo\rwörld", 2, 0), "wörld");
        // Out-of-range / empty input stay benign.
        assert_eq!(get_words("a b", 5, 9), "");
        assert_eq!(get_words("   ", 1, 0), "");
    }

    #[test]
    fn delete_word_preserves_leading_whitespace() {
        // The MM custom scroll bar findSprite parse: ` text "name"` →
        // delete word 1 must keep the leading space so the next delete char 1
        // removes the space (not the opening quote).
        assert_eq!(del_word(" text \"name\"", 1, 0), " \"name\"");
    }

    #[test]
    fn delete_word_basic_and_delimiters() {
        // Removes word + the following whitespace run.
        assert_eq!(del_word("a b c", 1, 0), "b c");
        assert_eq!(del_word("a b c", 2, 0), "a c");
        // Last word: removes the preceding whitespace too.
        assert_eq!(del_word("a b c", 3, 0), "a b");
        // Interior runs of whitespace: only the deleted gap goes.
        assert_eq!(del_word("a   b   c", 2, 0), "a   c");
    }
}

#[cfg(test)]
mod nested_chunk_write_tests {
    use super::*;
    use crate::player::testing::{run_test, TestPlayer};

    fn sym(player: &mut DirPlayer, s: &str) -> DatumRef {
        player.alloc_datum(Datum::Symbol(Symbol::from_str(s)))
    }

    #[test]
    fn a_word_of_a_line_is_written_back_into_the_source() {
        crate::player::init_symbol_table();
        run_test(async {
            let _p = TestPlayer::new();
            // member("Label").line[3].word[1] = "4/4" on a three-line text.
            let (source, chunk, args) = reserve_player_mut(|player| {
                let source = player.alloc_datum(Datum::String("Den Dybe\r\n(gange)\r\n0/4 x".to_string()));
                let line = StringChunkExpr { chunk_type: StringChunkType::Line, start: 3, end: 3, item_delimiter: ',' };
                let chunk = player.alloc_datum(Datum::StringChunk(StringChunkSource::Datum(source.clone()), line, "0/4 x".to_string()));
                let args = vec![sym(player, "word"), player.alloc_datum(Datum::Int(1)), player.alloc_datum(Datum::String("4/4".to_string()))];
                (source, chunk, args)
            });
            StringChunkHandlers::set_nested_chunk(&chunk, &args).unwrap();
            let text = reserve_player_mut(|player| player.get_datum(&source).string_value().unwrap());
            assert_eq!(text, "Den Dybe\r\n(gange)\r\n4/4 x");
        });
    }

    #[test]
    fn a_range_form_writes_the_whole_range() {
        crate::player::init_symbol_table();
        run_test(async {
            let _p = TestPlayer::new();
            let (source, chunk, args) = reserve_player_mut(|player| {
                let source = player.alloc_datum(Datum::String("a b c d".to_string()));
                let whole = StringChunkExpr { chunk_type: StringChunkType::Line, start: 1, end: 1, item_delimiter: ',' };
                let chunk = player.alloc_datum(Datum::StringChunk(StringChunkSource::Datum(source.clone()), whole, "a b c d".to_string()));
                let args = vec![sym(player, "word"), player.alloc_datum(Datum::Int(2)), player.alloc_datum(Datum::Int(3)), player.alloc_datum(Datum::String("X".to_string()))];
                (source, chunk, args)
            });
            StringChunkHandlers::set_nested_chunk(&chunk, &args).unwrap();
            let text = reserve_player_mut(|player| player.get_datum(&source).string_value().unwrap());
            assert_eq!(text, "a X d");
        });
    }
}

#[cfg(test)]
mod chunk_write_tests {
    use super::StringChunkUtils;
    use crate::director::lingo::datum::{StringChunkExpr, StringChunkType};

    fn chars(start: i32, end: i32) -> StringChunkExpr {
        StringChunkExpr { chunk_type: StringChunkType::Char, start, end, item_delimiter: ',' }
    }

    #[test]
    fn a_range_past_the_end_replaces_to_the_end() {
        // The form a movie uses to relabel a field: char[1..10] on a shorter text.
        assert_eq!(StringChunkUtils::string_by_putting_into_chunk("100 x 8", &chars(1, 10), "10 x 6").unwrap(), "10 x 6");
        assert_eq!(StringChunkUtils::string_by_putting_into_chunk("", &chars(1, 10), "10 x 6").unwrap(), "10 x 6");
    }

    #[test]
    fn a_range_inside_keeps_both_sides() {
        assert_eq!(StringChunkUtils::string_by_putting_into_chunk("ABCDEFGH", &chars(3, 5), "xy").unwrap(), "ABxyFGH");
        assert_eq!(StringChunkUtils::string_by_putting_into_chunk("ABCDEFGHIJKLMNOP", &chars(1, 10), "4 x 8").unwrap(), "4 x 8KLMNOP");
    }
}
