//! loop_table_local.py: a global array a loop indexes, held in a pointer local assigned just before the loop.
//! All inputs return `Vec` cleanly without `"ni"` fallbacks (`header=None` is treated as `""`).
use super::csource::{blank, find, rfind_char};
use super::integer_repair_support::edit;
use super::loop_address_hoist_repairs::loops_of;
use super::pattern_repairs::{close, group, re, rstrip, Edit};
use super::wave3_m_util::find_ch;
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "loop_table_local";
const LIMIT: usize = 4;
const IDENT: &str = r"[A-Za-z_]\w*";

fn esc(t: &[char]) -> String {
    escape(t).into_iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some((span_a, span_b)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', span_a, span_b) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let body = &clean[opening..end];
    let blank_hdr = blank(header);
    let array_re = re(&format!(r"\bextern\b[^;(){{}}=]*?\b({IDENT})\s*\[[^\[\];]*\]\s*;"));
    let mut declared: Vec<Text> = Vec::new();
    for text in [&clean[..span_a], &blank_hdr[..]] {
        for m in array_re.find_all(text) {
            let arr = group(text, &m, 1).to_vec();
            if !declared.contains(&arr) {
                declared.push(arr);
            }
        }
    }
    let loops = loops_of(&clean, opening, end);
    let mut raw_ctx = Vec::with_capacity(clean.len() + 1 + header.len());
    raw_ctx.extend_from_slice(&clean);
    raw_ctx.push('\n');
    raw_ctx.extend_from_slice(header);
    let used: BTreeSet<Text> = re(IDENT).find_all(&raw_ctx).iter().map(|m| group(&raw_ctx, m, 0).to_vec()).collect();
    let literal_re = re(r"\s*(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*\s*\]");
    let mut found: Vec<(Text, usize, Vec<usize>)> = Vec::new();
    let mut single: Vec<(Text, usize, Vec<usize>)> = Vec::new();
    for array in declared {
        let ea = esc(&array);
        let uses: Vec<usize> = re(&format!(r"(?<![\w.>]){ea}\b"))
            .find_all(body)
            .into_iter()
            .map(|m| opening + m[0].unwrap())
            .collect();
        if uses.len() < 2 {
            continue;
        }
        let sub_re = re(&format!(r"{ea}\s*\["));
        let mut subscripts = Vec::with_capacity(uses.len());
        for &at in &uses {
            let Some(m) = sub_re.match_at(&clean, at) else { break };
            subscripts.push(m[1].unwrap());
        }
        if subscripts.len() != uses.len() {
            continue;
        }
        if re(&format!(r"(?:^|(?<=[;{{}}]))\s*(?:{IDENT}[\s*]+)+{ea}\s*\[[^\]]*\]\s*[;=]"))
            .search(body, 0)
            .is_some()
        {
            continue;
        }
        let indexed: Vec<usize> = uses
            .iter()
            .zip(subscripts.iter())
            .filter_map(|(&at, &after)| literal_re.match_at(&clean, after).is_none().then_some(at))
            .collect();
        let Some(loop_pos) = loops.iter().find_map(|&(a, b)| indexed.iter().any(|&at| a <= at && at < b).then_some(a)) else {
            continue;
        };
        if !matches!(rstrip(&clean[..loop_pos]).last(), Some(';' | '{' | '}')) {
            continue;
        }
        let replaced: Vec<usize> = uses.into_iter().filter(|&at| at >= loop_pos).collect();
        if replaced.len() > 1 {
            found.push((array, loop_pos, replaced));
        } else {
            single.push((array, loop_pos, replaced));
        }
    }
    let apply = |chosen: &[(Text, usize, Vec<usize>)]| -> (String, Text) {
        let mut names = used.clone();
        let mut changes: Vec<Edit> = Vec::new();
        let mut declarations = Text::new();
        let mut settings: Vec<(usize, Vec<Text>)> = Vec::new();
        for (array, loop_pos, replaced) in chosen {
            let mut local = cs("table");
            let mut n = 2usize;
            while names.contains(&local) {
                local = cs(&format!("table{n}"));
                n += 1;
            }
            names.insert(local.clone());
            declarations.extend_from_slice(&cs("\n    __typeof__("));
            declarations.extend_from_slice(array);
            declarations.extend_from_slice(&cs("[0]) *"));
            declarations.extend_from_slice(&local);
            declarations.push(';');
            let mut stmt = local.clone();
            stmt.extend_from_slice(&cs(" = "));
            stmt.extend_from_slice(array);
            stmt.push(';');
            if let Some(entry) = settings.iter_mut().find(|(lp, _)| *lp == *loop_pos) {
                entry.1.push(stmt);
            } else {
                settings.push((*loop_pos, vec![stmt]));
            }
            for &at in replaced {
                changes.push((at, at + array.len(), local.clone()));
            }
        }
        for (loop_pos, lines) in settings {
            let line = (rfind_char(source, '\n', loop_pos) + 1) as usize;
            let indent: Text = source[line..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
            let mut block = Text::new();
            for text_line in lines {
                block.extend_from_slice(&text_line);
                block.push('\n');
                block.extend_from_slice(&indent);
            }
            changes.push((loop_pos, loop_pos, block));
        }
        changes.push((opening + 1, opening + 1, declarations));
        (FAMILY.to_string(), edit(source, &changes))
    };
    let mut results: Vec<(String, Text)> = found.iter().take(LIMIT - 1).map(|item| apply(std::slice::from_ref(item))).collect();
    if found.len() > 1 {
        results.push(apply(&found));
    }
    let rem = LIMIT.saturating_sub(results.len());
    results.extend(single.iter().take(rem).map(|item| apply(std::slice::from_ref(item))));
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_table_local.variants" => {
            let header = if a.len() > 2 && a[2] != "none" { text(a[2]) } else { vec![] };
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| {
                tuple(&[s(&cs(f)), s(t)])
            }))
        }
        _ => None,
    }
}
