//! Rust-only repair: jointly fold a split counter post-increment (`ptr = (T *)(cnt * stride + base);
//! upd = cnt; upd += 1; cnt = upd;`) and a split 8-byte display-list cursor advance (`p = G; [do {]
//! G = (u8 *)p + 8; *(s32 *)p = W0; *(s32 *)((u8 *)p + 4) = W1; [} while (0);]`) into their
//! idiomatic post-increment forms (`ptr = (T *)(base + cnt++ * stride);` and a block-scoped
//! 8-byte `Gfx`-shaped union cursor `G++`).
//!
//! Under IDO 7.1 (`-O2 -mips2`), both post-increments shift the compiler's round-robin temporary
//! register ring (`$t3`..`$t9`). Applying either rewrite alone worsens register allocation
//! (on a 102-instruction N64 lighting helper, folding only the counter post-increment moves
//! score 125 -> 250 and folding only the display-list cursor moves 125 -> 210), so single-step
//! search never chains them. Applying both together drops the saved best from 125 -> 20 directly
//! (and from the commuted float-add seed, 105 -> 0).
use super::csource::{blank, find};
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{finditer, group, re, re_m, slice};
use super::wave3_m_util::strip;
use super::{cs, escape, RustRepairMeta};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "coupled_counter_and_command_postinc";
const MAX_CHILDREN: usize = 4;
const BYTE_PTR_TYPE: &str = r"(?:void|u8|s8|char|unsigned\s+char|signed\s+char)";
const WORD_TYPE: &str = r"(?:s32|u32|int|unsigned(?:\s+int)?|signed(?:\s+int)?|long|unsigned\s+long)";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(s: &str) -> String {
    st(&escape(&cs(s)))
}

fn count_word(text: &[char], word: &str) -> usize {
    let we = esc(word);
    re(&format!(r"(?<![\w.>]){we}\b")).find_all(text).len()
}

fn split_lines(t: &[char]) -> Vec<Text> {
    t.split(|&c| c == '\n').map(|x| x.to_vec()).collect()
}

fn indent_of(t: &[char]) -> String {
    t.iter().take_while(|&&c| c == ' ' || c == '\t').collect()
}

/// Split an expression on top-level `+` (outside `()`, `[]`, `{}`).
fn split_top_level_add(expr: &str) -> Option<(String, String)> {
    let mut depth = 0i32;
    let mut split_at = None;
    let bytes = expr.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'+' if depth == 0 => {
                // Ignore `++` or `+=`
                let prev = i.checked_sub(1).map(|k| bytes[k]);
                let next = bytes.get(i + 1).copied();
                if prev == Some(b'+') || next == Some(b'+') || next == Some(b'=') {
                    continue;
                }
                if split_at.is_some() {
                    return None;
                }
                split_at = Some(i);
            }
            _ => {}
        }
    }
    let idx = split_at?;
    let lhs = expr[..idx].trim().to_string();
    let rhs = expr[idx + 1..].trim().to_string();
    if lhs.is_empty() || rhs.is_empty() {
        return None;
    }
    Some((lhs, rhs))
}

fn strip_outer_parens(expr: &str) -> &str {
    let mut s = expr.trim();
    loop {
        if !(s.starts_with('(') && s.ends_with(')')) {
            return s;
        }
        let mut depth = 0i32;
        let mut wraps_all = true;
        for (i, b) in s.bytes().enumerate() {
            match b {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 && i + 1 < s.len() {
                        wraps_all = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if wraps_all && depth == 0 {
            s = s[1..s.len() - 1].trim();
        } else {
            return s;
        }
    }
}

/// Match `CNT * STRIDE` or `CNT << SHIFT` (with optional outer parens).
fn parse_scaled_counter(term: &str) -> Option<(String, String, String)> {
    let inner = strip_outer_parens(term);
    let pat = re(&format!(
        r"^({IDENT})\s*(\*|<<)\s*(0x[0-9a-fA-F]+|[0-9]+)$"
    ));
    let chars = cs(inner);
    let m = pat.match_at(&chars, 0)?;
    let cnt = st(group(&chars, &m, 1));
    let op = st(group(&chars, &m, 2));
    let scale = st(group(&chars, &m, 3));
    Some((cnt, op, scale))
}

struct CounterSeq {
    start_line: usize,
    end_line: usize, // exclusive
    indent: String,
    lhs: String,
    cast: String,
    base: String,
    cnt: String,
    op: String,
    scale: String,
    upd_tmp: Option<String>,
}

fn try_match_counter_seq(lines: &[Text], plain: &[Text], start: usize) -> Option<CounterSeq> {
    let head_re = re(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*((?:\([ \t]*[^()]+\*[ \t]*\)\s*)?)\((.+)\)\s*;\s*$"
    ));
    let pl = &plain[start];
    let head_m = head_re.match_at(pl, 0)?;
    let indent = st(group(pl, &head_m, 1));
    let lhs = st(group(pl, &head_m, 2));
    let cast = st(group(pl, &head_m, 3));
    let inner_start = head_m[8].unwrap();
    let inner_end = head_m[9].unwrap();
    let inner_orig = st(&lines[start][inner_start..inner_end]);

    let (t1, t2) = split_top_level_add(&inner_orig)?;
    let (base, cnt, op, scale) = if let Some((c, o, s)) = parse_scaled_counter(&t1) {
        (t2, c, o, s)
    } else if let Some((c, o, s)) = parse_scaled_counter(&t2) {
        (t1, c, o, s)
    } else {
        return None;
    };
    if count_word(&cs(&base), &cnt) > 0 || lhs == cnt {
        return None;
    }

    // Collect up to 3 non-blank lines following `start` at the same indent.
    let mut next_lines: Vec<usize> = vec![];
    let mut idx = start + 1;
    while idx < plain.len() && next_lines.len() < 3 {
        if strip(&plain[idx]).is_empty() {
            idx += 1;
            continue;
        }
        if indent_of(&plain[idx]) != indent {
            break;
        }
        next_lines.push(idx);
        idx += 1;
    }
    if next_lines.is_empty() {
        return None;
    }

    let ce = esc(&cnt);
    let body0 = &plain[next_lines[0]][indent.len()..];

    // Form 1 (1 line): `cnt += 1;` / `cnt = cnt + 1;` / `cnt++;` / `++cnt;`
    let inc1_re = re(&format!(
        r"^(?:{ce}\s*\+=\s*1|{ce}\s*=\s*{ce}\s*\+\s*1|{ce}\s*\+\+|\+\+\s*{ce})\s*;\s*$"
    ));
    if inc1_re.match_at(body0, 0).is_some() {
        return Some(CounterSeq {
            start_line: start,
            end_line: next_lines[0] + 1,
            indent,
            lhs,
            cast,
            base,
            cnt,
            op,
            scale,
            upd_tmp: None,
        });
    }

    // Form 2 (2 lines): `tmp = cnt + 1; cnt = tmp;`
    if next_lines.len() >= 2 {
        let tmp_inc_re = re(&format!(r"^({IDENT})\s*=\s*{ce}\s*\+\s*1\s*;\s*$"));
        if let Some(m) = tmp_inc_re.match_at(body0, 0) {
            let tmp = st(group(body0, &m, 1));
            if tmp != cnt {
                let te = esc(&tmp);
                let store_re = re(&format!(r"^{ce}\s*=\s*{te}\s*;\s*$"));
                let body1 = &plain[next_lines[1]][indent.len()..];
                if store_re.match_at(body1, 0).is_some() {
                    return Some(CounterSeq {
                        start_line: start,
                        end_line: next_lines[1] + 1,
                        indent,
                        lhs,
                        cast,
                        base,
                        cnt,
                        op,
                        scale,
                        upd_tmp: Some(tmp),
                    });
                }
            }
        }
    }

    // Form 3 (3 lines): `tmp = cnt; tmp += 1; cnt = tmp;` (or `tmp = tmp + 1;`)
    if next_lines.len() >= 3 {
        let copy_re = re(&format!(r"^({IDENT})\s*=\s*{ce}\s*;\s*$"));
        if let Some(m) = copy_re.match_at(body0, 0) {
            let tmp = st(group(body0, &m, 1));
            if tmp != cnt {
                let te = esc(&tmp);
                let step_re = re(&format!(
                    r"^(?:{te}\s*\+=\s*1|{te}\s*=\s*{te}\s*\+\s*1|{te}\s*\+\+)\s*;\s*$"
                ));
                let store_re = re(&format!(r"^{ce}\s*=\s*{te}\s*;\s*$"));
                let body1 = &plain[next_lines[1]][indent.len()..];
                let body2 = &plain[next_lines[2]][indent.len()..];
                if step_re.match_at(body1, 0).is_some() && store_re.match_at(body2, 0).is_some() {
                    return Some(CounterSeq {
                        start_line: start,
                        end_line: next_lines[2] + 1,
                        indent,
                        lhs,
                        cast,
                        base,
                        cnt,
                        op,
                        scale,
                        upd_tmp: Some(tmp),
                    });
                }
            }
        }
    }

    None
}

struct CmdSeq {
    start_line: usize,
    end_line: usize, // exclusive
    indent: String,
    p: String,
    w0: String,
    w1: String,
}

fn strip_do_prefix(line: &[char]) -> &[char] {
    let s = strip(line);
    if let Some(rest) = s.strip_prefix(&['d', 'o']) {
        let after = strip(rest);
        if let Some(after_brace) = after.strip_prefix(&['{']) {
            return strip(after_brace);
        }
    }
    s
}

fn strip_while_suffix(line: &[char]) -> (&[char], bool) {
    let s = strip(line);
    let pat = re(r"^(.*?)\s*\}\s*while\s*\(\s*0\s*\)\s*;\s*$");
    if let Some(m) = pat.match_at(s, 0) {
        let end = m[3].unwrap();
        return (strip(&s[..end]), true);
    }
    (s, false)
}

fn try_match_cmd_seq(lines: &[Text], plain: &[Text], start: usize, g: &str) -> Option<CmdSeq> {
    let ge = esc(g);
    let head_re = re(&format!(r"^([ \t]*)({IDENT})\s*=\s*{ge}\s*;\s*$"));
    let head_m = head_re.match_at(&plain[start], 0)?;
    let indent = st(group(&plain[start], &head_m, 1));
    let p = st(group(&plain[start], &head_m, 2));
    if p == g {
        return None;
    }

    let pe = esc(&p);
    let adv_re = re(&format!(
        r"^{ge}\s*=\s*(?:\(\s*{BYTE_PTR_TYPE}\s*\*\s*\)\s*)?{pe}\s*\+\s*(?:8|0x8)\s*;\s*$"
    ));
    let w0_re = re(&format!(
        r"^\*\s*\(\s*\(\s*{WORD_TYPE}\s*\*\s*\)\s*{pe}\s*\)\s*=\s*([^;{{}}]+?)\s*;\s*$"
    ));
    let w1_re = re(&format!(
        r"^\*\s*\(\s*\(\s*{WORD_TYPE}\s*\*\s*\)\s*\(\s*\(\s*{BYTE_PTR_TYPE}\s*\*\s*\)\s*{pe}\s*\+\s*(?:4|0x4)\s*\)\s*\)\s*=\s*([^;{{}}]+?)\s*;\s*$"
    ));
    let close_while_re = re(r"^\}\s*while\s*\(\s*0\s*\)\s*;\s*$");

    let mut saw_adv = false;
    let mut w0: Option<String> = None;
    let mut w1: Option<String> = None;
    let mut in_do = false;
    let mut closed_do = false;
    let mut last_matched = start;

    let mut idx = start + 1;
    while idx < plain.len() && idx <= start + 6 {
        let pl = &plain[idx];
        if strip(pl).is_empty() {
            idx += 1;
            continue;
        }
        if indent_of(pl) != indent {
            break;
        }
        let body_plain_raw = &pl[indent.len()..];
        let body_orig_raw = &lines[idx][indent.len()..];

        if in_do && !closed_do && close_while_re.match_at(strip(body_plain_raw), 0).is_some() {
            closed_do = true;
            last_matched = idx;
            break;
        }

        let stripped_plain = strip_do_prefix(body_plain_raw);
        let stripped_orig = strip_do_prefix(body_orig_raw);
        if stripped_plain.len() < strip(body_plain_raw).len() {
            in_do = true;
        }
        let (stmt_plain, ended_do) = strip_while_suffix(stripped_plain);
        let (stmt_orig, _) = strip_while_suffix(stripped_orig);
        if ended_do {
            closed_do = true;
        }

        if !saw_adv && adv_re.match_at(stmt_plain, 0).is_some() {
            saw_adv = true;
            last_matched = idx;
            idx += 1;
            if ended_do {
                break;
            }
            continue;
        }

        if w0.is_none() {
            if let Some(m) = w0_re.match_at(stmt_plain, 0) {
                let a = m[2].unwrap();
                let b = m[3].unwrap();
                let expr = st(strip(&stmt_orig[a..b]));
                if !expr.is_empty() {
                    w0 = Some(expr);
                    last_matched = idx;
                    idx += 1;
                    if ended_do || (saw_adv && w1.is_some() && !in_do) {
                        break;
                    }
                    continue;
                }
            }
        }

        if w1.is_none() {
            if let Some(m) = w1_re.match_at(stmt_plain, 0) {
                let a = m[2].unwrap();
                let b = m[3].unwrap();
                let expr = st(strip(&stmt_orig[a..b]));
                if !expr.is_empty() {
                    w1 = Some(expr);
                    last_matched = idx;
                    idx += 1;
                    if ended_do || (saw_adv && w0.is_some() && !in_do) {
                        break;
                    }
                    continue;
                }
            }
        }

        break;
    }

    if in_do && !closed_do {
        return None;
    }
    if saw_adv && w0.is_some() && w1.is_some() {
        Some(CmdSeq {
            start_line: start,
            end_line: last_matched + 1,
            indent,
            p,
            w0: w0.unwrap(),
            w1: w1.unwrap(),
        })
    } else {
        None
    }
}

fn pick_record_name(source: &[char], header: &[char]) -> String {
    let id_re = re(IDENT);
    let mut taken: BTreeSet<String> = id_re
        .find_all(source)
        .iter()
        .map(|m| st(&source[m[0].unwrap()..m[1].unwrap()]))
        .collect();
    taken.extend(
        id_re
            .find_all(header)
            .iter()
            .map(|m| st(&header[m[0].unwrap()..m[1].unwrap()])),
    );
    let mut name = "GfxCmdPair".to_string();
    while taken.contains(&name) {
        name.push('_');
    }
    name
}

fn pick_local_name(seqs: &[CmdSeq]) -> String {
    let mut name = "_g".to_string();
    while seqs.iter().any(|s| {
        count_word(&cs(&s.w0), &name) > 0 || count_word(&cs(&s.w1), &name) > 0
    }) {
        name.push('_');
    }
    name
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some((fn_start, fn_end)) = find(source, name) else {
        return vec![];
    };
    let clean = blank(source);
    let Some(rel_open) = clean[fn_start..fn_end].iter().position(|&c| c == '{') else {
        return vec![];
    };
    let opening = fn_start + rel_open;

    let body_src = slice(source, opening, fn_end);
    let body_clean = slice(&clean, opening, fn_end);
    let lines = split_lines(body_src);
    let plain = split_lines(body_clean);
    if lines.len() != plain.len() {
        return vec![];
    }

    // 1. Find scaled-counter + split-increment sequences in the function body.
    let mut counter_seqs: Vec<CounterSeq> = vec![];
    let mut i = 0usize;
    while i < plain.len() {
        if let Some(cseq) = try_match_counter_seq(&lines, &plain, i) {
            // If a helper local `upd_tmp` was used, ensure it isn't read after the sequence.
            let mut ok = true;
            if let Some(tmp) = &cseq.upd_tmp {
                let after: Text = plain[cseq.end_line..].join(&'\n');
                if count_word(&after, tmp) > 0 {
                    ok = false;
                }
            }
            if ok {
                i = cseq.end_line;
                counter_seqs.push(cseq);
                continue;
            }
        }
        i += 1;
    }
    if counter_seqs.is_empty() {
        return vec![];
    }

    // 2. Find extern byte/void* globals used solely for 8-byte command emission sequences.
    let mut outside = slice(&clean, 0, opening).to_vec();
    outside.push(' ');
    outside.extend_from_slice(&clean[fn_end..]);

    let clean_header = blank(header);
    let ext_re = re_m(&format!(
        r"^([ \t]*)extern[ \t]+{BYTE_PTR_TYPE}[ \t]*\*[ \t]*({IDENT})[ \t]*;"
    ));

    let mut out: Vec<(Text, Text)> = vec![];
    for hit in finditer(&ext_re, &clean, 0, fn_start) {
        if out.len() >= MAX_CHILDREN {
            break;
        }
        let ext_start = hit[0].unwrap();
        let ext_end = hit[1].unwrap();
        let ext_indent = st(group(&clean, &hit, 1));
        let g = st(group(&clean, &hit, 2));
        if cs(&g) == name || count_word(&clean_header, &g) > 0 || count_word(&outside, &g) != 1 {
            continue;
        }

        let mut cmd_seqs: Vec<CmdSeq> = vec![];
        let mut j = 0usize;
        while j < plain.len() {
            if let Some(seq) = try_match_cmd_seq(&lines, &plain, j, &g) {
                j = seq.end_line;
                cmd_seqs.push(seq);
            } else {
                j += 1;
            }
        }
        if cmd_seqs.is_empty() {
            continue;
        }

        // Verify `g` is not referenced outside the matched command sequences or inside W0/W1.
        let mut masked = plain.clone();
        for seq in &cmd_seqs {
            for line in &mut masked[seq.start_line..seq.end_line] {
                line.clear();
            }
        }
        let remainder: Text = masked.join(&'\n');
        if count_word(&remainder, &g) != 0 {
            continue;
        }
        if cmd_seqs.iter().any(|s| {
            count_word(&cs(&s.w0), &g) > 0 || count_word(&cs(&s.w1), &g) > 0
        }) {
            continue;
        }

        // Ensure counter sequences and command sequences do not overlap.
        let overlaps = counter_seqs.iter().any(|c| {
            cmd_seqs
                .iter()
                .any(|m| c.start_line < m.end_line && m.start_line < c.end_line)
        });
        if overlaps {
            continue;
        }

        let record = pick_record_name(source, header);
        let local_name = pick_local_name(&cmd_seqs);

        // Apply both counter post-increment(s) and command cursor post-increment(s) together.
        // Try `base + cnt++ * stride` first (idiomatic `&base[cnt++]`), then `cnt++ * stride + base`.
        for base_first in [true, false] {
            let mut new_lines = lines.clone();
            let mut edits: Vec<(usize, usize, Vec<Text>)> = vec![];

            for cseq in &counter_seqs {
                let scaled = format!("{}++ {} {}", cseq.cnt, cseq.op, cseq.scale);
                let sum = if base_first {
                    format!("{} + {}", cseq.base, scaled)
                } else {
                    format!("{} + {}", scaled, cseq.base)
                };
                let line = format!("{}{} = {}({});", cseq.indent, cseq.lhs, cseq.cast, sum);
                edits.push((cseq.start_line, cseq.end_line, vec![cs(&line)]));
            }

            let mut candidate_locals: BTreeSet<String> = BTreeSet::new();
            for seq in &cmd_seqs {
                candidate_locals.insert(seq.p.clone());
                let ind = &seq.indent;
                let rep = vec![
                    cs(&format!("{ind}{{")),
                    cs(&format!(
                        "{ind}    {record} *{local_name} = ({record} *)({g}++);"
                    )),
                    cs(&format!("{ind}    {local_name}->words.w0 = {};", seq.w0)),
                    cs(&format!(
                        "{ind}    {local_name}->words.w1 = (unsigned int)({});",
                        seq.w1
                    )),
                    cs(&format!("{ind}}}")),
                ];
                edits.push((seq.start_line, seq.end_line, rep));
            }

            edits.sort_by(|a, b| b.0.cmp(&a.0));
            for (s, e, rep) in edits {
                new_lines.splice(s..e, rep);
            }

            // Drop now-unused pointer local declarations for `p`.
            let joined_tmp: Text = new_lines.join(&'\n');
            let clean_tmp = blank(&joined_tmp);
            let mut drop_lines: BTreeSet<usize> = BTreeSet::new();
            for var in &candidate_locals {
                let ve = esc(var);
                let decl_re = re(&format!(r"^[ \t]*{BYTE_PTR_TYPE}\s*\*\s*{ve}\s*;\s*$"));
                let mut decl_idx = None;
                let mut decl_count = 0usize;
                for (k, line) in new_lines.iter().enumerate() {
                    let lc = blank(line);
                    if decl_re.match_at(&lc, 0).is_some() {
                        decl_idx = Some(k);
                        decl_count += 1;
                    }
                }
                if decl_count == 1 && count_word(&clean_tmp, var) == 1 {
                    drop_lines.insert(decl_idx.unwrap());
                }
            }
            if !drop_lines.is_empty() {
                new_lines = new_lines
                    .into_iter()
                    .enumerate()
                    .filter(|(k, _)| !drop_lines.contains(k))
                    .map(|(_, l)| l)
                    .collect();
            }

            let new_body: Text = new_lines.join(&'\n');
            let typedef_and_ext = format!(
                "{ext_indent}typedef union {{\n\
                 {ext_indent}    struct {{\n\
                 {ext_indent}        unsigned int w0;\n\
                 {ext_indent}        unsigned int w1;\n\
                 {ext_indent}    }} words;\n\
                 {ext_indent}    long long force_structure_alignment;\n\
                 {ext_indent}}} {record};\n\
                 {ext_indent}extern {record} *{g};"
            );

            let mut cand = Vec::with_capacity(source.len() + typedef_and_ext.len());
            cand.extend_from_slice(&source[..ext_start]);
            cand.extend(cs(&typedef_and_ext));
            cand.extend_from_slice(&source[ext_end..opening]);
            cand.extend(new_body);
            cand.extend_from_slice(&source[fn_end..]);

            if cand != source && !out.iter().any(|(_, t)| *t == cand) {
                out.push((cs(FAMILY), cand));
                if out.len() >= MAX_CHILDREN {
                    break;
                }
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "coupled_counter_and_command_postinc.variants" => Some(list(
            &variants(&text(a[0]), &text(a[1]), &text(a[2])),
            |(f, t)| tuple(&[s(f), s(t)]),
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, name: &str, header: &str) -> Vec<String> {
        variants(&cs(src), &cs(name), &cs(header))
            .into_iter()
            .map(|(fam, text)| {
                assert_eq!(st(&fam), FAMILY);
                st(&text)
            })
            .collect()
    }

    #[test]
    fn folds_coupled_counter_and_do_while_command_cursor() {
        let src = "\
extern u16 gBufIdx;
extern void *gDlPtr;
extern s32 gLightCnt;
extern s32 gBufs[];
extern s32 gSlotCnt;

void emit_light(s32 r) {
    u8 *temp_v0;
    void *temp_a1;
    s32 upd1;

    temp_v0 = (u8 *)(gSlotCnt * 8 + gBufs[gBufIdx]);
    upd1 = gSlotCnt;
    upd1 += 1;
    gSlotCnt = upd1;
    temp_v0[0] = r;
    temp_a1 = gDlPtr;
    do { gDlPtr = (u8 *)temp_a1 + 8;
    *((s32 *)temp_a1) = (((gLightCnt * 2 + 0x86) & 0xFF) << 16) | 0x03000010;
    *((s32 *)((u8 *)temp_a1 + 4)) = (s32)temp_v0; } while (0);
}
";
        let out = run(src, "emit_light", "");
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("temp_v0 = (u8 *)(gBufs[gBufIdx] + gSlotCnt++ * 8);"));
        assert!(out[0].contains("extern GfxCmdPair *gDlPtr;"));
        assert!(out[0].contains("GfxCmdPair *_g = (GfxCmdPair *)(gDlPtr++);"));
        assert!(out[0].contains("_g->words.w0 = (((gLightCnt * 2 + 0x86) & 0xFF) << 16) | 0x03000010;"));
        assert!(out[0].contains("_g->words.w1 = (unsigned int)((s32)temp_v0);"));
        assert!(!out[0].contains("void *temp_a1;"));
        assert!(!out[0].contains("upd1 = gSlotCnt;"));

        assert!(out[1].contains("temp_v0 = (u8 *)(gSlotCnt++ * 8 + gBufs[gBufIdx]);"));
    }

    #[test]
    fn folds_plain_increment_and_unwrapped_command_cursor() {
        let src = "\
extern u8 *gDl;
extern s32 gBase;
extern s32 gIdx;

void emit_item(s32 x) {
    u8 *p;
    u8 *q;

    p = (u8 *)(gBase + gIdx * 16);
    gIdx += 1;
    p[0] = x;
    q = gDl;
    gDl = q + 8;
    *((u32 *)((u8 *)q + 4)) = (u32)p;
    *((u32 *)q) = 0x03000010;
}
";
        let out = run(src, "emit_item", "");
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("p = (u8 *)(gBase + gIdx++ * 16);"));
        assert!(out[0].contains("GfxCmdPair *_g = (GfxCmdPair *)(gDl++);"));
        assert!(out[0].contains("_g->words.w0 = 0x03000010;"));
        assert!(out[0].contains("_g->words.w1 = (unsigned int)((u32)p);"));
        assert!(!out[0].contains("u8 *q;"));
    }

    #[test]
    fn skips_when_only_one_half_is_present_or_header_declares_cursor() {
        let only_cmd = "\
extern void *gDl;
void f(s32 x) {
    void *q;
    q = gDl;
    gDl = (u8 *)q + 8;
    *((s32 *)q) = 0x03000010;
    *((s32 *)((u8 *)q + 4)) = x;
}
";
        assert!(run(only_cmd, "f", "").is_empty());

        let header_decl = "\
extern void *gDl;
extern s32 gBase;
extern s32 gIdx;
void f(s32 x) {
    u8 *p;
    void *q;
    p = (u8 *)(gBase + gIdx * 8);
    gIdx += 1;
    q = gDl;
    gDl = (u8 *)q + 8;
    *((s32 *)q) = 0x03000010;
    *((s32 *)((u8 *)q + 4)) = (s32)p;
}
";
        assert!(run(header_decl, "f", "extern void *gDl;\n").is_empty());
    }
}
