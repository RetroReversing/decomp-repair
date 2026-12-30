//! m2c_value_temporaries.py: m2c's block temporaries holding memory reads and index arithmetic, written back at reads.
//!
//! `variants(source, name)` is total on valid `(str, str)` inputs and never returns `None`/`"ni"`.
use crate::scan::py_isspace;
use super::integer_repair_support::words;
use super::c_scan::enclosing_block;
use super::csource::{blank, find, find_char, rfind_char, strip, sub_with};
use super::integer_repair_support::edit;
use super::pattern_repairs::{close, finditer, re, re_m, rstrip, slice, Edit};
use super::wave10_p_util::{gn, gspan};
use super::wave3_m_util::find_sub;
use super::{cs, escape, rx};
use crate::pyre::Regex;
use std::collections::BTreeSet;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "m2c_value_temporaries";
const READBACK: &str = "m2c_value_temporaries_readback";
const ID: &str = r"[A-Za-z_]\w*";

fn is_not_call(s: &[char]) -> bool {
    matches!(
        s.iter().collect::<String>().as_str(),
        "if" | "while" | "for" | "switch" | "return" | "sizeof" | "M2C_FIELD"
    )
}

fn is_type_word(s: &[char]) -> bool {
    matches!(
        s.iter().collect::<String>().as_str(),
        "s8" | "u8" | "s16" | "u16" | "s32" | "u32" | "int" | "char" | "void" | "struct" | "volatile" | "const"
    )
}

fn is_narrow(s: &[char]) -> bool {
    matches!(s.iter().collect::<String>().as_str(), "u8" | "s8" | "u16" | "s16")
}

fn re_call() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"(?<![\w.>])({ID})\s*\(")))
}

fn re_store_op() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?<![=!<>])(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--"))
}

fn re_ptr_paren() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\(\s*\*"))
}

fn re_subscript_end() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?:\[[^\[\]]*\]\)*)\Z"))
}

fn re_id_end() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"({ID})\Z")))
}

fn re_decl() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re_m(&format!(r"^[ \t]*(?P<type>{ID})(?:[ \t]+|[ \t]*\*+[ \t]*)(?P<name>{ID})[ \t]*;[ \t]*\n")))
}

fn re_bad_val() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\+\+|--|(?<![=!<>])=(?!=)|\bvolatile\b"))
}

fn re_member_tail() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"->\s*(\w+)\)*$"))
}

fn re_word() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"(?<![\w])({ID})")))
}

fn re_simple_written() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"(?:\w+|(?&)?{ID}\[[^\[\]]*\])\Z")))
}

fn re_deref_addr() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"\*\s*\(?&({ID}\[[^\[\]]*\])\)?")))
}

fn calls(text: &[char]) -> bool {
    re_call()
        .find_all(text)
        .iter()
        .any(|m| !is_not_call(&text[m[2].unwrap()..m[3].unwrap()]))
}

fn trim_end_space_paren(mut s: &[char]) -> &[char] {
    while let Some(&c) = s.last() {
        if c == ' ' || c == ')' {
            s = &s[..s.len() - 1];
        } else {
            break;
        }
    }
    s
}

fn stores(text: &[char]) -> Option<BTreeSet<Text>> {
    let mut names = BTreeSet::new();
    for m in re_store_op().find_all(text) {
        let left = rstrip(&text[..m[0].unwrap()]);
        let mark_pos = [';', '{', '}']
            .into_iter()
            .map(|c| rfind_char(left, c, left.len()))
            .max()
            .unwrap()
            + 1;
        let statement = strip(&left[mark_pos as usize..]);
        if statement.starts_with(&['*'])
            || (re_ptr_paren().match_at(statement, 0).is_some()
                && find_sub(statement, &cs("->"), 0).is_none())
        {
            return None;
        }
        let mut lhs = trim_end_space_paren(left);
        let mut count = 1usize;
        while count > 0 && lhs.ends_with(&[']']) {
            if let Some(sub_m) = re_subscript_end().search(lhs, 0) {
                lhs = &lhs[..sub_m[0].unwrap()];
                count = 1;
            } else {
                count = 0;
            }
            lhs = trim_end_space_paren(lhs);
        }
        if let Some(nm) = re_id_end().search(lhs, 0) {
            names.insert(lhs[nm[2].unwrap()..nm[3].unwrap()].to_vec());
        }
    }
    Some(names)
}

fn block_end(clean: &[char], position: usize, end: usize) -> usize {
    let opening = enclosing_block(clean, position as isize, 0).unwrap_or(-1);
    let closing = if opening >= 0 {
        close(clean, opening as usize, '{', '}')
    } else {
        None
    };
    closing.map_or(end, |c| if c > 0 { c - 1 } else { end })
}

fn statement_start(clean: &[char], position: usize) -> usize {
    let pos = [';', '{', '}']
        .into_iter()
        .map(|c| rfind_char(clean, c, position))
        .max()
        .unwrap()
        + 1;
    pos as usize
}

fn kept(clean: &[char], start: usize, read: usize, words: &BTreeSet<Text>) -> bool {
    let between = slice(clean, start, start.max(statement_start(clean, read)));
    if calls(between) {
        return false;
    }
    let Some(stored) = stores(between) else {
        return false;
    };
    words.iter().all(|w| !stored.contains(w))
}

/// A loop entered after the assignment comes round to the read again: whether its body, after the read, sets the local
/// (one of `sets`) or stores a word of the value, so that the second pass reads something else.
fn changed_in_loop(clean: &[char], start: usize, read: usize, sets: &[usize], words: &BTreeSet<Text>) -> bool {
    (start..read).filter(|&i| clean[i] == '{').any(|open| {
        let Some(shut) = close(clean, open, '{', '}').filter(|&c| c > read) else {
            return false;
        };
        let head = slice(clean, head_start(clean, open), open);
        re_m(r"^\s*(?:for|while|do)\b").search(head, 0).is_some()
            && (sets.iter().any(|&s| read < s && s < shut)
                || stores(slice(clean, read, shut - 1)).is_some_and(|stored| words.iter().any(|w| stored.contains(w))))
    })
}

/// Where the statement that opens the block at `open` starts: past the last `;`, `{` or `}` outside its own parentheses.
fn head_start(clean: &[char], open: usize) -> usize {
    let mut depth = 0;
    for i in (0..open).rev() {
        match clean[i] {
            ')' => depth += 1,
            '(' => depth -= 1,
            ';' | '{' | '}' if depth == 0 => return i + 1,
            _ => {}
        }
    }
    0
}

/// The start of the line holding the `=` that the word at `p` follows, past blanks and one cast.
fn stored_on(clean: &[char], p: usize) -> Option<usize> {
    let back = |mut q: usize| {
        while q > 0 && py_isspace(clean[q - 1]) {
            q -= 1;
        }
        q
    };
    let mut q = back(p);
    if q > 0 && clean[q - 1] == ')' {
        q = back(clean[..q - 1].iter().rposition(|&c| c == '(')?);
    }
    (q > 0 && clean[q - 1] == '=').then(|| clean[..q].iter().rposition(|&c| c == '\n').map_or(0, |n| n + 1))
}

fn one(source: &[char], name: &[char], readback: bool) -> Option<Text> {
    let span = find(source, name)?;
    let clean = blank(source);
    let opening = find_char(&clean[..span.1], '{', span.0);
    let end = if opening >= 0 {
        close(&clean, opening as usize, '{', '}')
    } else {
        None
    }?;
    if end == 0 {
        return None;
    }
    let opening = opening as usize;

    // where each identifier stands: each local searched the function several times over, for minutes on a large one
    let found = words(&clean);
    for declared in finditer(re_decl(), &clean, opening, end) {
        let local = gn(&clean, &declared, re_decl(), "name");
        let kind = gn(&clean, &declared, re_decl(), "type");
        if kind == cs("return") || kind == cs("goto") || kind == cs("volatile") {
            continue;
        }
        let esc_local = escape(&local);
        let sets_re = rx(
            &[
                &cs(r"^[ \t]*"),
                &esc_local,
                &cs(r"[ \t]*=(?!=)\s*(?P<value>[^;{}]+);[ \t]*\n"),
            ],
            crate::pyre::MULTILINE,
        );
        let at = found.at.get(local.as_slice()).map_or(&[][..], |v| v.as_slice());
        let at = &at[..at.partition_point(|&p| p + local.len() <= end)];
        let mut sets: Vec<Vec<Option<usize>>> = vec![];
        for &p in at {
            let mut line = p;
            while line > 0 && matches!(clean[line - 1], ' ' | '\t') {
                line -= 1;
            }
            if (line > 0 && clean[line - 1] != '\n') || sets.last().is_some_and(|s| line < s[1].unwrap()) {
                continue;
            }
            sets.extend(sets_re.match_at(&clean[..end], line));
        }
        sets.retain(|s| s[0].unwrap() > opening);
        if sets.is_empty() {
            continue;
        }

        let decl_s = declared[0].unwrap();
        let decl_e = declared[1].unwrap();
        let read_re = rx(&[&cs(r"(?<![\w.>])"), &esc_local, &cs(r"\b")], 0);
        let member = |p: usize| p > 0 && matches!(clean[p - 1], '.' | '>');
        let reads: Vec<(usize, usize)> = at
            .iter()
            .filter_map(|&ms| {
                if ms > opening
                    && !member(ms)
                    && !(decl_s <= ms && ms < decl_e)
                    && !sets.iter().any(|s| {
                        let vs = gspan(s, &sets_re, "value").unwrap().0;
                        s[0].unwrap() <= ms && ms < vs
                    })
                {
                    Some((ms, ms + local.len()))
                } else {
                    None
                }
            })
            .collect();

        // `++`, `--` or an address-of before it, or `++`, `--` or a compound assignment after it
        let stepped = rx(&[&cs(r"\s*(?:\+\+|--|[-+*/%&|^]=|<<=|>>=)")], 0);
        let changed = at.iter().filter(|&&p| p >= opening).any(|&p| {
            let mut q = p;
            while q > opening && py_isspace(clean[q - 1]) {
                q -= 1;
            }
            let pair = q >= opening + 2 && clean[q - 2] == clean[q - 1] && matches!(clean[q - 1], '+' | '-');
            let address = q > opening
                && clean[q - 1] == '&'
                && (q - 1 == opening || !(matches!(clean[q - 2], '&' | ')' | ']' | '_') || clean[q - 2].is_alphanumeric()));
            pair || address || (!member(p) && stepped.match_at(&clean[..end], p + local.len()).is_some())
        });
        if changed {
            continue;
        }

        let mut edits: Vec<Edit> = vec![(decl_s, decl_e, vec![])];
        let mut covered: BTreeSet<usize> = BTreeSet::new();
        let mut failed = false;

        for (number, assigned) in sets.iter().enumerate() {
            let (val_s, val_e) = gspan(assigned, &sets_re, "value").unwrap();
            let assign_s = assigned[0].unwrap();
            let assign_e = assigned[1].unwrap();
            let value = strip(&clean[val_s..val_e]);
            if calls(value)
                || re_bad_val().search(value, 0).is_some()
                || read_re.search(value, 0).is_some()
            {
                failed = true;
                break;
            }
            if is_narrow(&kind) {
                let Some(mem) = re_member_tail().search(value, 0) else {
                    failed = true;
                    break;
                };
                let member = &value[mem[2].unwrap()..mem[3].unwrap()];
                if rx(&[&cs(r"\b"), &kind, &cs(r"\s+"), &escape(member), &cs(r"\s*;")], 0)
                    .search(&clean, 0)
                    .is_none()
                {
                    failed = true;
                    break;
                }
            }
            let words: BTreeSet<Text> = re_word()
                .find_all(value)
                .into_iter()
                .map(|m| value[m[2].unwrap()..m[3].unwrap()].to_vec())
                .filter(|w| !is_type_word(w))
                .collect();
            let mut stop = block_end(&clean, assign_e, end);
            if number + 1 < sets.len() {
                stop = stop.min(sets[number + 1][0].unwrap());
            }
            let written_raw = strip(slice(source, val_s, val_e));
            let written = if re_simple_written().match_at(written_raw, 0).is_some()
                || (written_raw.starts_with(&['('])
                    && close(written_raw, 0, '(', ')') == Some(written_raw.len()))
            {
                written_raw.to_vec()
            } else {
                let mut wrapped = vec!['('];
                wrapped.extend_from_slice(written_raw);
                wrapped.push(')');
                wrapped
            };

            let mut store_hits: Vec<(usize, usize, usize, Text)> = vec![];
            if readback {
                let store_re = rx(
                    &[
                        &cs(r"^[ \t]*(?P<to>[^;{}\n]*->\s*(?P<member>\w+)\)?)[ \t]*=[ \t]*(?:\(\s*s32\s*\)\s*)?"),
                        &esc_local,
                        &cs(r"\s*;"),
                    ],
                    crate::pyre::MULTILINE,
                );
                // a store ends `= name;` or `= (s32) name;`, on the line its `=` is on: only those lines are matched, as a
                // search of the whole function for every assignment took minutes
                let mut lines: Vec<usize> = at.iter().filter(|&&p| p >= assign_e && p < stop).filter_map(|&p| stored_on(&clean, p)).collect();
                lines.dedup();
                for s in lines.into_iter().filter_map(|line| store_re.match_at(&clean[..stop], line)) {
                    if s[0].unwrap() >= assign_e {
                        let (ts, te) = gspan(&s, &store_re, "to").unwrap();
                        let mem = gn(&clean, &s, &store_re, "member");
                        store_hits.push((s[1].unwrap(), ts, te, mem));
                    }
                }
            }

            edits.push((assign_s, assign_e, vec![]));
            for &(rs, re_pos) in &reads {
                if !(assign_e <= rs && rs < stop) {
                    continue;
                }
                // a label between the two is another path to the read, which may carry another value
                if re_m(r"^[ \t]*(?:case\b[^;{}\n]*|default[ \t]*|[A-Za-z_]\w*):(?!:)").search(slice(&clean, assign_e, rs), 0).is_some() {
                    failed = true;
                    break;
                }
                let starts: Vec<usize> = sets.iter().filter_map(|s| s[0]).collect();
                if changed_in_loop(&clean, assign_e, rs, &starts, &words) {
                    failed = true;
                    break;
                }
                let mut new_text = written.clone();
                for &(store_e, to_s, to_e, ref mem) in &store_hits {
                    if store_e <= rs && rs <= block_end(&clean, store_e, end) {
                        let mut mset = BTreeSet::new();
                        mset.insert(mem.clone());
                        if kept(&clean, store_e, rs, &mset) {
                            new_text = strip(slice(source, to_s, to_e)).to_vec();
                            break;
                        }
                    }
                }
                if new_text == written && !kept(&clean, assign_e, rs, &words) {
                    failed = true;
                    break;
                }
                edits.push((rs, re_pos, new_text));
                covered.insert(rs);
            }
            if failed {
                break;
            }
        }
        if !failed && covered.len() == reads.len() && reads.iter().all(|&(rs, _)| covered.contains(&rs)) {
            let text = edit(source, &edits);
            return Some(sub_with(re_deref_addr(), &text, |t, m| {
                t[m[2].unwrap()..m[3].unwrap()].to_vec()
            }));
        }
    }
    None
}

fn all(source: &[char], name: &[char], readback: bool) -> Option<Text> {
    let mut text = source.to_vec();
    let mut changed = 0usize;
    for _ in 0..40 {
        let Some(step) = one(&text, name, readback) else {
            break;
        };
        text = step;
        changed += 1;
    }
    if changed > 1 {
        Some(text)
    } else {
        None
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let mut result: Vec<(String, Text)> = vec![];
    for (family, readback) in [(READBACK, true), (FAMILY, false)] {
        if let Some(text) = all(source, name, readback) {
            if !result.iter().any(|(_, t)| t == &text) {
                result.push((family.to_string(), text));
            }
        }
    }
    result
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
        "m2c_value_temporaries.variants" => {
            if a.len() < 2 || !is_valid_wire_str(a[0]) || !is_valid_wire_str(a[1]) {
                return Some("ni".to_string());
            }
            let res = variants(&text(a[0]), &text(a[1]));
            Some(list(&res, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_under_a_label_another_path_jumps_to_is_not_read_back() {
        let source = cs("void f(void *arg0) {\n    f32 var_fv0;\n    s32 var_v0;\n    if (g > 0.0f) {\n        var_fv0 = -4000.0f;\n        var_v0 = a > -4000.0f;\n        goto block_17;\n    }\n    if (g < 0.0f) {\n        var_fv0 = 4000.0f;\n        var_v0 = a < 4000.0f;\nblock_17:\n        if (var_v0) {\n            h = var_fv0;\n        }\n    }\n}\n");
        assert!(variants(&source, &cs("f")).is_empty());
    }

    #[test]
    fn a_value_the_loop_changes_after_the_read_stays() {
        let child = |body: &str| {
            let source = format!("void f(s32 *t) {{\n    s32 i;\n    s32 *temp_p;\n\n{body}}}\n");
            one(&cs(&source), &cs("f"), false).map(|c| c.iter().collect::<String>())
        };
        let walk = "    temp_p = (s32 *) t;\n    for (i = 0; i < 4; i++) {\n        g(temp_p);\n        temp_p = &t[i + 1];\n    }\n";
        assert!(child(walk).is_none());
        assert!(child(&walk.replace("        temp_p = &t[i + 1];\n", "        t = 0;\n")).is_none());
        // the same read with nothing after it is folded
        let c = child(&walk.replace("        temp_p = &t[i + 1];\n", "")).unwrap();
        assert!(c.contains("g(((s32 *) t));") && !c.contains("temp_p"), "{c}");
    }
}
