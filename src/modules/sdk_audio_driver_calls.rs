//! sdk_audio_driver_calls.py: adapt SDK synthesizer calls (`alSynSetVol`, etc.) to driverless `n_*` variants.
//! Returns `None` (`"ni"`) when `header` is `None` (`"none"`) and execution reaches `header + '\n' + source` (line 69).
use super::cs;
use super::csource::{blank, find, strip};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, splice, Edit};
use super::wave10_p_util::gn;
use crate::pyre::Regex;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "sdk_audio_driver_calls";
const IDENT: &str = r"[A-Za-z_]\w*";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    super::escape(t).iter().collect()
}

fn call_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(&format!(
            r"\b(?P<name>alSynSetVol|alSynSetPan|alSynSetPitch|alSynSetFXMix)\s*\(\s*(?P<player>{IDENT})\s*->\s*drvr\s*,\s*"
        ))
    })
}
fn body_bad_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re_m(r"\bvolatile\b|\b(?:asm|__asm__)\b|^\s*#"))
}
fn decl_bad_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\btypedef\b[^;]*\bvolatile\b[^;]*[({]|\b(?:class|template|operator)\b|::"))
}
fn typedef_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\btypedef\s+([^;{}]+);"))
}
fn typedef_name_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"({IDENT})\s*$")))
}
fn volatile_word_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bvolatile\b"))
}
fn s16_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\b(?:s16|short)\b"))
}
fn s32_time_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\b(?:s32|int|ALMicroTime)\b"))
}
fn f32_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\b(?:f32|float)\b"))
}
fn pan_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\b(?:u8|s32|int|ALPan)\b"))
}
fn volatile_drvr_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bvolatile\b[^;{}]*\bdrvr\b|\bdrvr\b[^;{}]*\bvolatile\b"))
}

fn prototype(text: &[char], symbol: &str, driverless: bool) -> Option<(String, Vec<Text>)> {
    let decl_re = re(&format!(
        r"\b(?P<result>void|s32|u32|int)\s+{}\s*\((?P<args>[^()]*)\)\s*;",
        esc(&cs(symbol))
    ));
    for found in decl_re.find_all(text) {
        let raw_args = gn(text, &found, &decl_re, "args");
        let mut args: Vec<Text> = raw_args
            .split(|&c| c == ',')
            .map(|a| strip(a).to_vec())
            .collect();
        if !driverless {
            if args.is_empty() || !args[0].contains(&'*') {
                continue;
            }
            args.remove(0);
        }
        let result = st(&gn(text, &found, &decl_re, "result"));
        if symbol.ends_with("SetVol") {
            if args.len() == 3
                && args[0].contains(&'*')
                && s16_re().search(&args[1], 0).is_some()
                && s32_time_re().search(&args[2], 0).is_some()
            {
                return Some((result, args));
            }
        } else if symbol.ends_with("SetPitch") {
            if args.len() == 2 && args[0].contains(&'*') && f32_re().search(&args[1], 0).is_some() {
                return Some((result, args));
            }
        } else if args.len() == 2 && args[0].contains(&'*') && pan_re().search(&args[1], 0).is_some() {
            return Some((result, args));
        }
    }
    None
}

fn target_calls(asm: &[char], symbol: &str) -> usize {
    let pat = re_m(&format!(
        r"^(?!\s*(?:#|//))[^#\n]*?\b(?:jal|jalx|bal)\s+{}\b(?![ \t]*[+-])",
        esc(&cs(symbol))
    ));
    pat.find_all(asm).len()
}

fn volatile_typedefs(text: &[char]) -> BTreeSet<Text> {
    let declarations: Vec<Text> = typedef_re()
        .find_all(text)
        .into_iter()
        .map(|m| group(text, &m, 1).to_vec())
        .collect();
    let mut aliases: BTreeSet<Text> = BTreeSet::new();
    let name_re = typedef_name_re();
    let vol_re = volatile_word_re();
    loop {
        let before = aliases.len();
        for declaration in &declarations {
            if let Some(m) = name_re.search(declaration, 0) {
                let nm = group(declaration, &m, 1).to_vec();
                if vol_re.search(declaration, 0).is_some()
                    || aliases.iter().any(|alias| {
                        re(&format!(r"\b{}\b", esc(alias)))
                            .search(declaration, 0)
                            .is_some()
                    })
                {
                    aliases.insert(nm);
                }
            }
        }
        if aliases.len() == before {
            return aliases;
        }
    }
}

pub fn variants(
    source: &[char],
    name: &[char],
    header: Option<&[char]>,
    asm: Option<&[char]>,
) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else {
        return Some(vec![]);
    };
    let Some(asm) = asm.filter(|x| !x.is_empty()) else {
        return Some(vec![]);
    };
    let clean = blank(source);
    let body = slice(&clean, span.0, span.1);
    if body_bad_re().search(body, 0).is_some() {
        return Some(vec![]);
    }
    let header = header?;
    let mut raw_decls = Vec::with_capacity(header.len() + 1 + source.len());
    raw_decls.extend_from_slice(header);
    raw_decls.push('\n');
    raw_decls.extend_from_slice(source);
    let declarations = blank(&raw_decls);
    if decl_bad_re().search(&declarations, 0).is_some() {
        return Some(vec![]);
    }
    let volatile_types = volatile_typedefs(&declarations);
    let c_re = call_re();
    let mut edits: Vec<(String, Vec<Edit>)> = vec![];
    let mut prototypes: BTreeMap<String, Text> = BTreeMap::new();
    for found in finditer(c_re, &clean, span.0, span.1) {
        let original = st(&gn(&clean, &found, c_re, "name"));
        let f_start = found[0].unwrap();
        let f_end = found[1].unwrap();
        let before = rstrip(slice(&clean, span.0, f_start));
        if before.ends_with(&['.']) || before.ends_with(&['-', '>']) {
            continue;
        }
        let esc_orig = esc(&cs(&original));
        if re(&format!(r"\(\s*\*\s*{esc_orig}\s*\)"))
            .search(body, 0)
            .is_some()
            || re(&format!(r"\b{IDENT}\s+{esc_orig}\s*[;=]"))
                .search(body, 0)
                .is_some()
        {
            continue;
        }
        let replacement = format!("n_{original}");
        let player = gn(&clean, &found, c_re, "player");
        let esc_player = esc(&player);
        if volatile_types.iter().any(|alias| {
            re(&format!(
                r"\b{}\b[^;{{}}]*\b(?:drvr|{esc_player})\b",
                esc(alias)
            ))
            .search(&declarations, 0)
            .is_some()
        }) {
            continue;
        }
        let player_str = st(&player);
        if [
            original.as_str(),
            replacement.as_str(),
            player_str.as_str(),
            "drvr",
        ]
        .iter()
        .any(|tok| {
            re_m(&format!(r"^\s*#\s*define\s+{}\b", esc(&cs(tok))))
                .search(&declarations, 0)
                .is_some()
        }) {
            continue;
        }
        if target_calls(asm, &replacement) == 0 {
            continue;
        }
        let Some(standard) = prototype(&declarations, &original, false) else {
            continue;
        };
        if prototype(&declarations, &replacement, true).is_none() {
            if standard.0 != "void"
                || re(&format!(
                    r"\b(?:void|s32|u32|int)\s+{}\s*\(",
                    esc(&cs(&replacement))
                ))
                .search(&declarations, 0)
                .is_some()
            {
                continue;
            }
            let arg_list: Vec<String> = standard.1.iter().map(|a| st(a)).collect();
            prototypes.insert(
                original.clone(),
                cs(&format!("void {replacement}({});\n", arg_list.join(", "))),
            );
        }
        if volatile_drvr_re().search(&declarations, 0).is_some() {
            continue;
        }
        let new_edit = (f_start, f_end, cs(&format!("{replacement}(")));
        if let Some((_, list)) = edits.iter_mut().find(|(k, _)| k == &original) {
            list.push(new_edit);
        } else {
            edits.push((original, vec![new_edit]));
        }
    }
    edits.retain(|(original, changes)| {
        let replacement = format!("n_{original}");
        let tc = target_calls(asm, &replacement);
        let existing = re(&format!(r"\b{}\s*\(", esc(&cs(&replacement))))
            .find_all(body)
            .len();
        tc >= changes.len() + existing
    });
    if edits.is_empty() {
        return Some(vec![]);
    }

    let apply = |changes: &[Edit], names: &[&str]| -> (String, Text) {
        let mut sorted = changes.to_vec();
        sorted.sort_by(|a, b| b.cmp(a));
        let mut text = splice(source.to_vec(), &sorted);
        let mut added = Text::new();
        for key in names {
            if let Some(p) = prototypes.get(*key) {
                added.extend_from_slice(p);
            }
        }
        if !added.is_empty() {
            let mut combined_text = Vec::with_capacity(text.len() + added.len());
            combined_text.extend_from_slice(&text[..span.0]);
            combined_text.extend_from_slice(&added);
            combined_text.extend_from_slice(&text[span.0..]);
            text = combined_text;
        }
        (FAMILY.to_string(), text)
    };

    let mut out: Vec<(String, Text)> = edits
        .iter()
        .map(|(key, changes)| apply(changes, &[key.as_str()]))
        .collect();
    let all_changes: Vec<Edit> = edits.iter().flat_map(|(_, c)| c.iter().cloned()).collect();
    let all_names: Vec<&str> = edits.iter().map(|(k, _)| k.as_str()).collect();
    let combined = apply(&all_changes, &all_names);
    if !out.contains(&combined) {
        out.push(combined);
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sdk_audio_driver_calls.variants" => {
            let header = if a.len() <= 2 {
                Some(vec![])
            } else if a[2] == "none" {
                None
            } else {
                Some(text(a[2]))
            };
            let asm = if a.len() > 3 && a[3] != "none" {
                Some(text(a[3]))
            } else {
                None
            };
            Some(
                match variants(&text(a[0]), &text(a[1]), header.as_deref(), asm.as_deref()) {
                    Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                    None => "ni".to_string(),
                },
            )
        }
        _ => None,
    }
}
