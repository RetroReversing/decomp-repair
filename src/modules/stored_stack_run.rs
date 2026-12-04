//! stored_stack_run.py: stack words stored one by one and then passed on as values, written as an array.
//!
//! `variants` returns `None` (`"ni"`) when a hex stack offset `sp<offset>` or `offset + 4 * i` overflows `u128`.
use super::csource::strip;
use super::integer_repair_support::{edit, split_args, view, View, IDENT};
use super::pattern_repairs::{close, finditer, lstrip, re, re_m, rstrip, slice, Edit};
use super::wave10_p_util::{gn, gspan};
use super::{cs, escape, rx};
use crate::pyre::Regex;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "stored_stack_run";
const LIMIT: usize = 4;

fn re_decl() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re_m(r"^[ \t]*(?P<type>f32|s32|u32|float|int)[ \t]+(?P<name>sp(?P<offset>[0-9A-Fa-f]+))[ \t]*;[ \t]*\n")
    })
}

fn re_call() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"(?<![\w.>])(?P<callee>{IDENT})\s*\(")))
}

fn re_bad_val() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"{IDENT}\s*\(|\+\+|--|(?<![=!<>])=(?!=)")))
}

fn re_bad_body() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\b(?:asm|__asm__|goto|volatile)\b"))
}

fn re_val_ident() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"(?<![\w.>]){IDENT}")))
}

fn is_keyword(name: &[char]) -> bool {
    matches!(
        name.iter().collect::<String>().as_str(),
        "if" | "while" | "for" | "switch" | "return" | "sizeof"
    )
}

fn trim(clean: &[char], start: usize, end: usize) -> (usize, usize) {
    let text = slice(clean, start, end);
    let left_trim = text.len() - lstrip(text).len();
    let right_trim = text.len() - rstrip(text).len();
    (start + left_trim, end - right_trim)
}

#[derive(Clone)]
struct StoreInfo {
    kind: Text,
    offset: u128,
    decl_start: usize,
    decl_end: usize,
    store_start: usize,
    store_end: usize,
    val_start: usize,
    val_end: usize,
}

fn collect_stores(part: &View) -> Result<Vec<(Text, StoreInfo)>, ()> {
    let clean = &part.clean;
    let mut found: Vec<(Text, StoreInfo)> = vec![];
    for decl in finditer(re_decl(), clean, part.opening, part.end) {
        let name = gn(clean, &decl, re_decl(), "name");
        let kind = gn(clean, &decl, re_decl(), "type");
        let off_str: String = gn(clean, &decl, re_decl(), "offset").iter().collect();
        let decl_s = decl[0].unwrap();
        let decl_e = decl[1].unwrap();

        let use_re = rx(&[&cs(r"(?<![\w.>])\b"), &escape(&name), &cs(r"\b")], 0);
        let uses: Vec<(usize, usize)> = use_re
            .find_all(&clean[..part.end])
            .into_iter()
            .filter_map(|m| {
                let s = m[0].unwrap();
                let e = m[1].unwrap();
                if s >= part.opening && !(decl_s <= s && s < decl_e) {
                    Some((s, e))
                } else {
                    None
                }
            })
            .collect();
        if uses.len() != 1
            || !matches!(rstrip(&clean[..uses[0].0]).last(), Some(';' | '{' | '}'))
        {
            continue;
        }
        let store_re = rx(
            &[&escape(&name), &cs(r"\s*=(?!=)\s*(?P<value>[^;{}]+?)\s*;")],
            0,
        );
        let Some(store) = store_re.match_at(clean, uses[0].0) else {
            continue;
        };
        let (val_s, val_e) = gspan(&store, &store_re, "value").unwrap();
        if re_bad_val().search(&clean[val_s..val_e], 0).is_some() {
            continue;
        }
        let offset = u128::from_str_radix(&off_str, 16).map_err(|_| ())?;
        let info = StoreInfo {
            kind,
            offset,
            decl_start: decl_s,
            decl_end: decl_e,
            store_start: store[0].unwrap(),
            store_end: store[1].unwrap(),
            val_start: val_s,
            val_end: val_e,
        };
        if let Some(pos) = found.iter().position(|(n, _)| n == &name) {
            found[pos].1 = info;
        } else {
            found.push((name, info));
        }
    }
    Ok(found)
}

fn run_at(
    source: &[char],
    part: &View,
    stores: &BTreeMap<Text, StoreInfo>,
    names: &[Text],
) -> Option<Text> {
    let clean = &part.clean;
    let values: Vec<Text> = names
        .iter()
        .map(|n| {
            let st = &stores[n];
            strip(slice(source, st.val_start, st.val_end)).to_vec()
        })
        .collect();
    let first = names.iter().map(|n| stores[n].store_start).min().unwrap();
    let last = names.iter().map(|n| stores[n].store_end).max().unwrap();

    for call in finditer(re_call(), clean, last, part.end) {
        let callee = gn(clean, &call, re_call(), "callee");
        if is_keyword(&callee) {
            continue;
        }
        let call_s = call[0].unwrap();
        let call_e = call[1].unwrap();
        let Some(end) = close(clean, call_e - 1, '(', ')') else {
            continue;
        };
        if end == 0 {
            continue;
        }
        let spans: Vec<(usize, usize)> = split_args(slice(clean, call_e, end - 1))
            .into_iter()
            .map(|(s, e)| trim(clean, call_e + s, call_e + e))
            .collect();
        let texts: Vec<Text> = spans
            .iter()
            .map(|&(s, e)| slice(source, s, e).to_vec())
            .collect();
        let at = if texts.len() >= values.len() {
            (0..=texts.len() - values.len()).find(|&i| texts[i..i + values.len()] == values[..])
        } else {
            None
        };
        let Some(at) = at else { continue };

        let between = slice(clean, first, call_s);
        if re_call()
            .find_all(between)
            .iter()
            .any(|m| !is_keyword(&gn(between, m, re_call(), "callee")))
            || between.contains(&'{')
            || between.contains(&'}')
        {
            return None;
        }

        for (value, name) in values.iter().zip(names.iter()) {
            let st = &stores[name];
            let between_store_call = slice(clean, st.store_end, call_s);
            let mut seen_tokens: BTreeSet<Text> = BTreeSet::new();
            for m in re_val_ident().find_all(value) {
                seen_tokens.insert(value[m[0].unwrap()..m[1].unwrap()].to_vec());
            }
            for token in seen_tokens {
                let write_re = rx(
                    &[
                        &cs(r"(?<![\w.>])\b"),
                        &escape(&token),
                        &cs(r"\b\s*(?:[-+*/|&^]|<<|>>)?=(?!=)"),
                    ],
                    0,
                );
                if write_re.search(between_store_call, 0).is_some() {
                    return None;
                }
            }
        }

        let array = &names[0];
        let decl = &stores[array];
        let indent: Text = clean[decl.decl_start..decl.decl_end]
            .iter()
            .take_while(|&&c| c == ' ' || c == '\t')
            .copied()
            .collect();
        let mut decl_repl = indent;
        decl_repl.extend_from_slice(&decl.kind);
        decl_repl.push(' ');
        decl_repl.extend_from_slice(array);
        decl_repl.extend_from_slice(&cs(&format!("[{}];\n", names.len())));
        let mut edits: Vec<Edit> = vec![(decl.decl_start, decl.decl_end, decl_repl)];
        for n in &names[1..] {
            let st = &stores[n];
            edits.push((st.decl_start, st.decl_end, vec![]));
        }
        for (index, name) in names.iter().enumerate() {
            let st = &stores[name];
            let mut arr_idx = array.clone();
            arr_idx.extend_from_slice(&cs(&format!("[{index}]")));
            edits.push((st.store_start, st.store_start + name.len(), arr_idx.clone()));
            edits.push((spans[at + index].0, spans[at + index].1, arr_idx));
        }
        return Some(edit(source, &edits));
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else {
        return Some(vec![]);
    };
    if re_bad_body().search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let Ok(store_list) = collect_stores(&part) else {
        return None;
    };
    let mut stores: BTreeMap<Text, StoreInfo> = BTreeMap::new();
    let mut by_offset: BTreeMap<(Text, u128), Text> = BTreeMap::new();
    let mut order: Vec<(Text, u128)> = Vec::new();
    for (n, info) in store_list {
        let key = (info.kind.clone(), info.offset);
        if !by_offset.contains_key(&key) {
            order.push(key.clone());
        }
        by_offset.insert(key, n.clone());
        stores.insert(n, info);
    }
    order.sort_by_key(|k| k.1);

    let mut out = vec![];
    let mut taken: BTreeSet<(Text, u128)> = BTreeSet::new();
    for (kind, offset) in order {
        if taken.contains(&(kind.clone(), offset)) {
            continue;
        }
        let mut run: Vec<Text> = vec![];
        loop {
            let Some(step) = (run.len() as u128).checked_mul(4) else {
                return None;
            };
            let Some(next_off) = offset.checked_add(step) else {
                return None;
            };
            let key = (kind.clone(), next_off);
            if let Some(n) = by_offset.get(&key) {
                run.push(n.clone());
            } else {
                break;
            }
        }
        for i in 0..run.len() {
            taken.insert((kind.clone(), offset + 4 * (i as u128)));
        }
        for length in (2..=run.len()).rev() {
            if let Some(child) = run_at(source, &part, &stores, &run[..length]) {
                out.push((FAMILY.to_string(), child));
                break;
            }
        }
    }
    out.truncate(LIMIT);
    Some(out)
}

fn is_valid_wire_str(s: &str) -> bool {
    if super::fmt::s(&[]) == "u:" {
        return s.starts_with("u:");
    }
    if s == "-" || s.starts_with("u:") {
        return true;
    }
    if s == "none" || s.starts_with('[') || s.starts_with('(') {
        return false;
    }
    s.split('.')
        .all(|h| !h.is_empty() && u32::from_str_radix(h, 16).ok().and_then(char::from_u32).is_some())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stored_stack_run.variants" => {
            if a.len() < 2 || !is_valid_wire_str(a[0]) || !is_valid_wire_str(a[1]) {
                return Some("ni".to_string());
            }
            let Some(res) = variants(&text(a[0]), &text(a[1])) else {
                return Some("ni".to_string());
            };
            Some(list(&res, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
