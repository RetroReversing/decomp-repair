//! Rust-only repair: a word parameter whose only read is a masked copy made first is the narrow parameter itself,
//! and the word parameters m2c invented after it go with the arguments they were only forwarded as.
//!
//! ```text
//! void f(s32 arg0, s32 arg1, s32 arg2) {        void f(u16 arg0) {
//!     u16 t;                                        if (arg0 >= 5) {
//!     t = arg0 & 0xFFFF;                     ->         g(&d, (s32) arg0);
//!     if (t >= 5) {                                  }
//!         g(&d, (s32) t, arg2);                 }
//! ```
//!
//! A narrow parameter is converted on entry (`andi` of `$a0`, then every use reads that register); the C with a word
//! parameter and a copy masks into a temporary and keeps the invented arguments alive. Neither edit alone helps (an N64
//! function, ido-5.3 -O2: 865, narrow only 895, arguments dropped only 1100, both 780, and 0 with one rule after), and
//! `parameter_width` keeps the mask while `parameter_copy_drop` wants it gone already.
//!
//! Children: the parameter retyped and the copy folded into it; and that with the trailing parameters dropped.
use super::escape;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "parameter_mask_copy_fold";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn text(s: &[char]) -> String {
    s.iter().collect()
}

/// `name` as a variable of its own (not a member).
fn word(name: &str) -> crate::pyre::Regex {
    re(&format!(r"(?<![\w.])(?<!->){name}\b"))
}

/// `source` without the trailing parameters after `kept` that nothing reads but as the last argument of a call, or
/// `None` when none can go.
fn without_trailing(source: &[char], name: &[char], kept: &str) -> Option<Text> {
    let mut current = source.to_vec();
    let mut dropped = false;
    loop {
        let part = view(&current, name)?;
        let n = text(&escape(name));
        let found = finditer(&re(&format!(r"\b{n}\s*\(")), &part.clean, 0, part.opening).pop()?;
        let start = found[1].unwrap();
        let close = start + slice(&part.clean, start, part.opening).iter().rposition(|&c| c == ')')?;
        let list = text(slice(&part.clean, start, close));
        let Some(comma) = list.rfind(',') else { break };
        let last = list[comma + 1..].trim();
        let Some(parameter) = last.rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next() else { break };
        if parameter.is_empty() || parameter == kept || !re(r"^(?:s32|u32|int)\s").search(&cs(last), 0).is_some() {
            break;
        }
        let forwarded = re(&format!(r",\s*{parameter}(?=\s*\))"));
        let mut edits: Vec<Edit> = vec![];
        let uses = finditer(&word(parameter), &part.clean, part.opening, part.end);
        let sites = finditer(&forwarded, &part.clean, part.opening, part.end);
        if uses.len() != sites.len() || !sites.iter().all(|m| is_call(&part.clean, m[1].unwrap())) {
            break;
        }
        for m in &sites {
            edits.push((m[0].unwrap(), m[1].unwrap(), vec![]));
        }
        edits.push((start + list[..comma].chars().count(), close, vec![]));
        edits.sort_by_key(|e| e.0);
        current = edit(&current, &edits);
        dropped = true;
    }
    dropped.then_some(current)
}

/// Whether the parenthesis closing just after `at` belongs to a call.
fn is_call(clean: &[char], at: usize) -> bool {
    let (mut depth, mut i) = (0i32, at);
    while i > 0 {
        i -= 1;
        match clean[i] {
            ')' => depth += 1,
            '(' if depth > 0 => depth -= 1,
            '(' => {
                let before = text(&clean[..i]);
                let before = before.trim_end();
                let tail = before.rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next().unwrap_or("");
                return !tail.is_empty() && !["if", "while", "for", "switch", "return", "sizeof"].contains(&tail);
            }
            ';' | '{' | '}' => return false,
            _ => {}
        }
    }
    false
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let n = text(&escape(name));
    let Some(found) = finditer(&re(&format!(r"\b{n}\s*\(")), &part.clean, 0, part.opening).pop() else { return vec![] };
    let start = found[1].unwrap();
    // the first statement after the declarations: `t = P & 0xFFFF;`
    let copy = re_m(r"\A(?:\s*(?!return\b)[A-Za-z_]\w*[\s*]+[A-Za-z_]\w*(?:\[\w+\])?\s*;)*\s*^[ \t]*([A-Za-z_]\w*)\s*=\s*([A-Za-z_]\w*)\s*&\s*(0[xX][fF]{4}|0[xX][fF]{2}|65535|255)\s*;[ \t]*\n");
    let body = slice(&part.clean, part.opening + 1, part.end);
    let Some(m) = copy.match_at(body, 0) else { return vec![] };
    let (local, parameter, mask) = (text(group(body, &m, 1)), text(group(body, &m, 2)), text(group(body, &m, 3)));
    let kind = if ["255", "0xff"].contains(&mask.to_ascii_lowercase().as_str()) { "u8" } else { "u16" };
    let at = part.opening + 1;
    let statement_end = at + span(&m, 0).1;
    let statement_start = at + m[2].unwrap() - (body[..m[2].unwrap()].iter().rev().take_while(|&&c| c == ' ' || c == '\t').count());
    let declaration = re_m(&format!(r"^[ \t]*{kind}\s+{local}\s*;[ \t]*\n"));
    let Some(declared) = finditer(&declaration, &part.clean, at, part.end).first().cloned() else { return vec![] };
    let signature = re(&format!(r"(?<=[(,])(\s*)(s32|u32|int)(\s+){parameter}\b(?=\s*[,)])"));
    let Some(typed) = finditer(&signature, &part.clean, start.saturating_sub(1), part.opening).first().cloned() else { return vec![] };
    // the copy is the parameter's only read, and the local is set only there and never has its address taken
    if finditer(&word(&parameter), &part.clean, part.opening, part.end).len() != 1
        || re(&format!(r"(?<![\w.>]){local}\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{local}\b|(?<!&)&\s*{local}\b"))
            .find_all(slice(&part.clean, statement_end, part.end))
            .len()
            > 0
    {
        return vec![];
    }
    let mut edits: Vec<Edit> = vec![
        (typed[4].unwrap(), typed[5].unwrap(), cs(kind)),
        (declared[0].unwrap(), declared[1].unwrap(), vec![]),
        (statement_start, statement_end, vec![]),
    ];
    for u in finditer(&word(&local), &part.clean, statement_end, part.end) {
        edits.push((u[0].unwrap(), u[1].unwrap(), cs(&parameter)));
    }
    edits.sort_by_key(|e| e.0);
    let folded = edit(source, &edits);
    let mut out = vec![(cs(FAMILY), folded.clone())];
    if let Some(shorter) = without_trailing(&folded, name, &parameter) {
        out.push((cs(FAMILY), shorter));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "parameter_mask_copy_fold.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).iter().map(|(_, t)| text(t)).collect()
    }

    const SOURCE: &str = "void f(s32 arg0, s32 arg1, s32 arg2, s32 arg3) {\n    u16 temp_t6;\n\n    temp_t6 = arg0 & 0xFFFF;\n    if (temp_t6 >= 5) {\n        g(&d, (s32) temp_t6, arg2, arg3);\n    }\n    D = temp_t6;\n}\n";

    #[test]
    fn folds_the_masked_copy_and_drops_the_forwarded_parameters() {
        let out = children(SOURCE);
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out[0].starts_with("void f(u16 arg0, s32 arg1, s32 arg2, s32 arg3) {"), "{}", out[0]);
        assert!(!out[0].contains("temp_t6") && out[0].contains("g(&d, (s32) arg0, arg2, arg3);"), "{}", out[0]);
        assert_eq!(out[1], "void f(u16 arg0) {\n\n    if (arg0 >= 5) {\n        g(&d, (s32) arg0);\n    }\n    D = arg0;\n}\n");
    }

    #[test]
    fn leaves_a_parameter_that_is_read_again_and_keeps_a_trailing_one_that_is_used() {
        assert!(children(&SOURCE.replace("D = temp_t6;", "D = arg0;")).is_empty());
        assert!(children(&SOURCE.replace("D = temp_t6;", "temp_t6++;")).is_empty());
        let out = children(&SOURCE.replace("D = temp_t6;", "D = arg3;"));
        assert_eq!(out.len(), 1, "{out:?}");
    }
}
