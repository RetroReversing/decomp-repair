//! Rust-only repair: rewrite a 32-bit word-pointer display-list emission sequence
//! (`p = G; [q = p;] G = p + 2; *p = W0; q[1] = W1;`) into a block-scoped 8-byte
//! `Gfx`-shaped union cursor post-increment:
//!
//! ```c
//! {
//!     GfxCursorPair *_g = (GfxCursorPair *)(G++);
//!     _g->words.w0 = W0;
//!     _g->words.w1 = (unsigned int)(W1);
//! }
//! ```
//!
//! Under IDO 5.3 (`-O2 -mips2`), libultra display-list macros such as
//! `gSPMatrix(gDisplayListPtr++, ...)` expand to a block-scoped `Gfx *_g = gDisplayListPtr++;`
//! with 8-byte alignment. When m2c or an earlier draft types the global cursor as `s32 *` and
//! steps it by `+ 2` through a spilled alias local (`sp4C = temp_v0;`), IDO allocates the
//! loaded pointer to `$a1` instead of `$v0` and shifts subsequent temporary registers. Existing
//! cursor families (`cursor_record_postfix`, `command_post_increment`, `gbi_block_cursor`) only
//! handle byte-pointer `+ 8` steps or already-typed `Gfx *` pointers, so they emit no variants.
//!
//! On a 51-instruction N64 display-list helper (`ido-5.3 -O2 -mips2`), rewriting the 5-line
//! `s32 *` cursor sequence into the block-scoped 8-byte union post-increment drops the saved
//! best from score 75 to 20 directly and enables the exact score-0 match.
use super::csource::{blank, find};
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{finditer, group, re, re_m, slice};
use super::wave3_m_util::strip;
use super::{cs, escape, RustRepairMeta};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "gbi_word_cursor_block";
const MAX_GLOBALS: usize = 3;
const MAX_CHILDREN: usize = 6;
const WORD_TYPE: &str = r"(?:s32|u32|int|unsigned(?:\s+int)?|signed(?:\s+int)?|long|unsigned\s+long)";
const BYTE_PTR: &str = r"(?:s8|u8|char|signed\s+char|unsigned\s+char)\s*\*";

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

struct Sequence {
    start_line: usize,
    end_line: usize, // exclusive
    indent: String,
    p: String,
    q: Option<String>,
    staged_temp: Option<String>,
    w0: String,
    w1: String,
}

fn try_match_sequence(
    lines: &[Text],
    plain: &[Text],
    start: usize,
    g: &str,
) -> Option<Sequence> {
    let ge = esc(g);
    let head_re = re(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*{ge}\s*;\s*$"
    ));
    let head_m = head_re.match_at(&plain[start], 0)?;
    let indent = st(group(&plain[start], &head_m, 1));
    let p = st(group(&plain[start], &head_m, 2));
    if p == g {
        return None;
    }

    let pe = esc(&p);
    let alias_re = re(&format!(r"^({IDENT})\s*=\s*{pe}\s*;\s*$"));
    let zero_p_re = re(&format!(r"^{pe}\s*=\s*(?:0|NULL)\s*;\s*$"));
    let addr_stage_re = re(&format!(
        r"^({IDENT})\s*=\s*(?:\([^;\n]*\)\s*)?&\s*{ge}\s*;\s*$"
    ));
    let temp_assign_re = re(&format!(r"^({IDENT})\s*=\s*([^;{{}}]+?)\s*;\s*$"));

    let mut q: Option<String> = None;
    let mut saw_adv = false;
    let mut adv_raw_8 = false;
    let mut saw_byte_store = false;
    let mut w0: Option<String> = None;
    let mut w1: Option<String> = None;
    let mut staged_addr_var: Option<String> = None;
    let mut staged_var: Option<String> = None;
    let mut staged_expr: Option<String> = None;

    let mut idx = start + 1;
    let mut matched_stmts = 0usize;
    let mut last_matched = start;

    while idx < plain.len() && matched_stmts < 7 {
        let pl = &plain[idx];
        if strip(pl).is_empty() {
            idx += 1;
            continue;
        }
        // Allow dead `p = 0;` after `q = p;` even if unindented.
        if q.is_some() && zero_p_re.match_at(strip(pl), 0).is_some() {
            matched_stmts += 1;
            last_matched = idx;
            idx += 1;
            continue;
        }
        if indent_of(pl) != indent {
            break;
        }
        let body_plain = &pl[indent.len()..];
        let body_orig = &lines[idx][indent.len()..];

        // 1. Optional alias copy: `q = p;`
        if q.is_none() {
            if let Some(m) = alias_re.match_at(body_plain, 0) {
                let cand = st(group(body_plain, &m, 1));
                if cand != p && cand != g {
                    q = Some(cand);
                    matched_stmts += 1;
                    last_matched = idx;
                    idx += 1;
                    continue;
                }
            }
        }

        let ptr_alt = match &q {
            Some(qv) => format!(r"(?:{}|{})", esc(&p), esc(qv)),
            None => esc(&p),
        };
        let adv_alt = format!(r"(?:{ptr_alt}|{ge})");

        // 2. Cursor advance: `G = p + 2;` / `G += 2;` / `G = (s8 *)p + 8;` / `G = (s32 *)((s8 *)p + 8);`
        //    or m2c's `G = p + 8;` (only accepted when paired with byte-offset/M2C_FIELD stores).
        if !saw_adv {
            let adv_word_re = re(&format!(
                r"^{ge}\s*(?:\+=\s*(?:2|0x2)|=\s*(?:\(\s*{WORD_TYPE}\s*\*\s*\)\s*)?\(?\s*(?:\(\s*{BYTE_PTR}\s*\)\s*\(?\s*{adv_alt}\s*\)?\s*\+\s*(?:8|0x8)|{adv_alt}\s*\+\s*(?:2|0x2))\s*\)?)\s*;\s*$"
            ));
            let adv_raw8_re = re(&format!(
                r"^{ge}\s*=\s*\(?\s*{adv_alt}\s*\+\s*(?:8|0x8)\s*\)?\s*;\s*$"
            ));
            if adv_word_re.match_at(body_plain, 0).is_some() {
                saw_adv = true;
                matched_stmts += 1;
                last_matched = idx;
                idx += 1;
                continue;
            }
            if adv_raw8_re.match_at(body_plain, 0).is_some() {
                saw_adv = true;
                adv_raw_8 = true;
                matched_stmts += 1;
                last_matched = idx;
                idx += 1;
                continue;
            }
        }

        // 3. Word-0 store: `*p = W0;`, `p[0] = W0;`, `(*(s32 *)((char *)(p) + 0)) = W0;`,
        //    or `M2C_FIELD(p, s32 *, 0) = W0;`
        if w0.is_none() {
            let w0_word_re = re(&format!(
                r"^(?:\*\s*{ptr_alt}|{ptr_alt}\s*\[\s*0\s*\])\s*=\s*([^;{{}}]+?)\s*;\s*$"
            ));
            let w0_byte_re = re(&format!(
                r"^(?:\(?\s*\*\s*\(\s*{WORD_TYPE}\s*\*\s*\)\s*\(\s*\(\s*{BYTE_PTR}\s*\)\s*\(?\s*{ptr_alt}\s*\)?\s*\+\s*(?:0|0x0)\s*\)\s*\)?|M2C_FIELD\s*\(\s*{ptr_alt}\s*,\s*{WORD_TYPE}\s*\*\s*,\s*(?:0|0x0)\s*\))\s*=\s*([^;{{}}]+?)\s*;\s*$"
            ));
            let matched = if let Some(m) = w0_word_re.match_at(body_plain, 0) {
                Some((m, false))
            } else if let Some(m) = w0_byte_re.match_at(body_plain, 0) {
                Some((m, true))
            } else {
                None
            };
            if let Some((m, is_byte)) = matched {
                let a = m[2].unwrap();
                let b = m[3].unwrap();
                let expr = st(strip(&body_orig[a..b]));
                if !expr.is_empty() {
                    if is_byte {
                        saw_byte_store = true;
                    }
                    w0 = Some(expr);
                    matched_stmts += 1;
                    last_matched = idx;
                    idx += 1;
                    if w1.is_some() {
                        break;
                    }
                    continue;
                }
            }
        }

        // 4. Word-1 store: `q[1] = W1;`, `*(q + 1) = W1;`, `(*(s32 *)((char *)(q) + 4)) = W1;`,
        //    or `M2C_FIELD(q, s32 *, 4) = W1;`
        if w1.is_none() {
            let w1_word_re = re(&format!(
                r"^(?:{ptr_alt}\s*\[\s*1\s*\]|\*\s*\(\s*{ptr_alt}\s*\+\s*1\s*\))\s*=\s*([^;{{}}]+?)\s*;\s*$"
            ));
            let w1_byte_re = re(&format!(
                r"^(?:\(?\s*\*\s*\(\s*{WORD_TYPE}\s*\*\s*\)\s*\(\s*\(\s*{BYTE_PTR}\s*\)\s*\(?\s*{ptr_alt}\s*\)?\s*\+\s*(?:4|0x4)\s*\)\s*\)?|M2C_FIELD\s*\(\s*{ptr_alt}\s*,\s*{WORD_TYPE}\s*\*\s*,\s*(?:4|0x4)\s*\))\s*=\s*([^;{{}}]+?)\s*;\s*$"
            ));
            let matched = if let Some(m) = w1_word_re.match_at(body_plain, 0) {
                Some((m, false))
            } else if let Some(m) = w1_byte_re.match_at(body_plain, 0) {
                Some((m, true))
            } else {
                None
            };
            if let Some((m, is_byte)) = matched {
                let a = m[2].unwrap();
                let b = m[3].unwrap();
                let expr = st(strip(&body_orig[a..b]));
                if !expr.is_empty() {
                    if let (Some(sv), Some(se)) = (&staged_var, &staged_expr) {
                        if expr == *sv {
                            w1 = Some(se.clone());
                        } else {
                            break;
                        }
                    } else if staged_addr_var.is_some() {
                        break;
                    } else {
                        w1 = Some(expr);
                    }
                    if is_byte {
                        saw_byte_store = true;
                    }
                    matched_stmts += 1;
                    last_matched = idx;
                    idx += 1;
                    if w0.is_some() {
                        break;
                    }
                    continue;
                }
            }
        }

        // 4a. Optional stray address staging: `tmp = &G;` before `tmp = call(..., tmp);`
        if w1.is_none() && saw_adv && w0.is_some() && staged_addr_var.is_none() && staged_var.is_none() {
            if let Some(m) = addr_stage_re.match_at(body_plain, 0) {
                let cand = st(group(body_plain, &m, 1));
                if cand != p && cand != g && q.as_deref() != Some(cand.as_str()) {
                    staged_addr_var = Some(cand);
                    matched_stmts += 1;
                    last_matched = idx;
                    idx += 1;
                    continue;
                }
            }
        }

        // 4b. Optional staged temp for W1: `tmp = <expr>;` immediately before `q[1] = tmp;`
        if w1.is_none() && saw_adv && w0.is_some() && staged_var.is_none() {
            if let Some(m) = temp_assign_re.match_at(body_plain, 0) {
                let cand = st(group(body_plain, &m, 1));
                let a = m[4].unwrap();
                let b = m[5].unwrap();
                let mut expr = st(strip(&body_orig[a..b]));
                let ok_name = cand != p
                    && cand != g
                    && q.as_deref() != Some(cand.as_str())
                    && staged_addr_var
                        .as_deref()
                        .map_or(true, |av| av == cand.as_str());
                if ok_name && !expr.is_empty() {
                    if let Some(av) = &staged_addr_var {
                        let av_re = re(&format!(r"(?<![\w.>]){}\b", esc(av)));
                        let expr_chars = cs(&expr);
                        let hits = av_re.find_all(&expr_chars);
                        if hits.is_empty() {
                            break;
                        }
                        let mut replaced = expr_chars;
                        let addr_rep = cs(&format!("&{g}"));
                        for hm in hits.iter().rev() {
                            replaced.splice(hm[0].unwrap()..hm[1].unwrap(), addr_rep.clone());
                        }
                        expr = st(&replaced);
                    }
                    staged_var = Some(cand);
                    staged_expr = Some(expr);
                    matched_stmts += 1;
                    last_matched = idx;
                    idx += 1;
                    continue;
                }
            }
        }

        break;
    }

    if saw_adv && w0.is_some() && w1.is_some() && (!adv_raw_8 || saw_byte_store) {
        Some(Sequence {
            start_line: start,
            end_line: last_matched + 1,
            indent,
            p,
            q,
            staged_temp: staged_var,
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
    let mut name = "GfxCursorPair".to_string();
    while taken.contains(&name) {
        name.push('_');
    }
    name
}

fn pick_local_name(seqs: &[Sequence]) -> String {
    let mut name = "_g".to_string();
    while seqs.iter().any(|s| {
        count_word(&cs(&s.w0), &name) > 0 || count_word(&cs(&s.w1), &name) > 0
    }) {
        name.push('_');
    }
    name
}

fn find_matching_paren(buf: &[char], lparen: usize, limit: usize) -> Option<usize> {
    let mut depth = 0i32;
    for i in lparen..limit {
        match buf[i] {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn split_top_level(buf: &[char], lparen: usize, rparen: usize) -> Vec<(usize, usize)> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut start = lparen + 1;
    for i in (lparen + 1)..rparen {
        match buf[i] {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                parts.push((start, i));
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < rparen || !parts.is_empty() {
        parts.push((start, rparen));
    }
    parts
}

/// Strip `&g` arguments from calls inside `expr` (both sole `f(&g)` and trailing/leading
/// `f(a, &g)`), returning the rewritten expression and `(callee, old_arity, removed_idx, drop_trailing)`
/// tuples so file-scope prototypes can be trimmed to match. When `drop_trailing` is true,
/// any leftover register arguments following `&g` (e.g. `f(a, &g, 0xE7000000)`) are also
/// stripped along with `&g`.
fn strip_addr_arg(
    expr: &str,
    g: &str,
    drop_trailing: bool,
) -> Option<(String, Vec<(String, usize, usize, bool)>)> {
    let ge = esc(g);
    let exact_addr = re(&format!(r"^\s*&\s*{ge}\s*$"));
    let call_re = re(&format!(r"\b({IDENT})\s*\("));
    let mut cur = cs(expr);
    let mut stripped: Vec<(String, usize, usize, bool)> = Vec::new();
    let mut changed = false;

    loop {
        let mut did_one = false;
        let hits = call_re.find_all(&cur);
        for m in hits.iter().rev() {
            let callee = st(group(&cur, m, 1));
            let lparen = m[1].unwrap() - 1;
            let Some(rparen) = find_matching_paren(&cur, lparen, cur.len()) else {
                continue;
            };
            let args = split_top_level(&cur, lparen, rparen);
            let Some(pos) = args
                .iter()
                .position(|&(a, b)| exact_addr.match_at(&cur[a..b], 0).is_some())
            else {
                continue;
            };
            let old_arity = args.len();
            let trim_tail = drop_trailing && pos + 1 < old_arity;
            let (del_a, del_b) = if trim_tail {
                if pos == 0 {
                    (args[0].0, args[old_arity - 1].1)
                } else {
                    (args[pos - 1].1, args[old_arity - 1].1)
                }
            } else if old_arity == 1 {
                (args[0].0, args[0].1)
            } else if pos + 1 == old_arity {
                (args[pos - 1].1, args[pos].1)
            } else {
                (args[pos].0, args[pos + 1].0)
            };
            cur.splice(del_a..del_b, []);
            stripped.push((callee, old_arity, pos, trim_tail));
            changed = true;
            did_one = true;
            break;
        }
        if !did_one {
            break;
        }
    }

    if changed {
        Some((st(&cur), stripped))
    } else {
        None
    }
}

/// Trim parameter `arg_idx` (and, when `drop_trailing` is true, all parameters from `arg_idx`
/// to the end) from a file-scope prototype of `callee` with `old_arity` parameters inside
/// `prefix`, when parameter `arg_idx` is a pointer type (`*`).
fn trim_callee_proto_in_prefix(
    prefix: &mut Text,
    callee: &str,
    old_arity: usize,
    arg_idx: usize,
    drop_trailing: bool,
) {
    let clean = blank(prefix);
    let ce = esc(callee);
    let pat = re_m(&format!(
        r"^[ \t]*(?:extern[ \t]+)?(?:void|s8|u8|s16|u16|s32|u32|f32|f64|int|char|short|long|{IDENT})(?:[ \t]*\*)*[ \t]+{ce}[ \t]*\("
    ));
    let Some(m) = pat.search(&clean, 0) else {
        return;
    };
    let lparen = m[1].unwrap() - 1;
    let Some(rparen) = find_matching_paren(&clean, lparen, clean.len()) else {
        return;
    };
    let mut k = rparen + 1;
    while k < clean.len() && (clean[k] == ' ' || clean[k] == '\t') {
        k += 1;
    }
    if k >= clean.len() || clean[k] != ';' {
        return;
    }
    let params = split_top_level(&clean, lparen, rparen);
    if params.len() != old_arity || arg_idx >= old_arity {
        return;
    }
    let p_slice = &clean[params[arg_idx].0..params[arg_idx].1];
    if !p_slice.contains(&'*') {
        return;
    }
    if drop_trailing && arg_idx + 1 < old_arity {
        if arg_idx == 0 {
            prefix.splice(params[0].0..params[old_arity - 1].1, cs("void"));
        } else {
            prefix.splice(params[arg_idx - 1].1..params[old_arity - 1].1, []);
        }
    } else if old_arity == 1 {
        prefix.splice(params[0].0..params[0].1, cs("void"));
    } else if arg_idx + 1 == old_arity {
        prefix.splice(params[arg_idx - 1].1..params[arg_idx].1, []);
    } else {
        prefix.splice(params[arg_idx].0..params[arg_idx + 1].0, []);
    }
}

fn render_variant(
    source: &[char],
    opening: usize,
    end: usize,
    ext_start: usize,
    ext_end: usize,
    ext_indent: &str,
    g: &str,
    record: &str,
    local_name: &str,
    seqs: &[Sequence],
    drop_addr_arg: bool,
    drop_trailing_after_addr: bool,
) -> Option<Text> {
    let body_src = slice(source, opening, end);
    let mut lines = split_lines(body_src);

    let mut addr_stripped = false;
    let mut stripped_calls: Vec<(String, usize, usize, bool)> = Vec::new();
    let mut candidate_locals: BTreeSet<String> = BTreeSet::new();

    for seq in seqs.iter().rev() {
        candidate_locals.insert(seq.p.clone());
        if let Some(q) = &seq.q {
            candidate_locals.insert(q.clone());
        }
        if let Some(st_var) = &seq.staged_temp {
            candidate_locals.insert(st_var.clone());
        }
        let w1 = if drop_addr_arg {
            match strip_addr_arg(&seq.w1, g, drop_trailing_after_addr) {
                Some((s, calls)) => {
                    addr_stripped = true;
                    stripped_calls.extend(calls);
                    s
                }
                None => seq.w1.clone(),
            }
        } else {
            seq.w1.clone()
        };
        let ind = &seq.indent;
        let replacement = vec![
            cs(&format!("{ind}{{")),
            cs(&format!("{ind}    {record} *{local_name} = ({record} *)({g}++);")),
            cs(&format!("{ind}    {local_name}->words.w0 = {};", seq.w0)),
            cs(&format!("{ind}    {local_name}->words.w1 = (unsigned int)({w1});")),
            cs(&format!("{ind}}}")),
        ];
        lines.splice(seq.start_line..seq.end_line, replacement);
    }

    if drop_addr_arg && !addr_stripped {
        return None;
    }

    // Drop now-unused local pointer or staged-temp declarations.
    let joined_tmp: Text = lines.join(&'\n');
    let clean_tmp = blank(&joined_tmp);
    let mut drop_lines: BTreeSet<usize> = BTreeSet::new();
    for var in &candidate_locals {
        let ve = esc(var);
        let decl_re = re(&format!(
            r"^[ \t]*(?:register\s+)?{WORD_TYPE}(?:\s*\*\s*|\s+){ve}\s*;\s*$"
        ));
        let mut decl_idx = None;
        let mut decl_count = 0usize;
        for (i, line) in lines.iter().enumerate() {
            let lc = blank(line);
            if decl_re.match_at(&lc, 0).is_some() {
                decl_idx = Some(i);
                decl_count += 1;
            }
        }
        if decl_count == 1 && count_word(&clean_tmp, var) == 1 {
            drop_lines.insert(decl_idx.unwrap());
        }
    }
    if !drop_lines.is_empty() {
        let mut filtered = Vec::with_capacity(lines.len());
        for (i, line) in lines.into_iter().enumerate() {
            if !drop_lines.contains(&i) {
                filtered.push(line);
            }
        }
        lines = filtered;
    }

    let new_body: Text = lines.join(&'\n');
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

    let mut prefix = Vec::with_capacity(opening + typedef_and_ext.len());
    prefix.extend_from_slice(&source[..ext_start]);
    prefix.extend(cs(&typedef_and_ext));
    prefix.extend_from_slice(&source[ext_end..opening]);
    for (callee, old_arity, arg_idx, drop_trailing) in stripped_calls {
        trim_callee_proto_in_prefix(&mut prefix, &callee, old_arity, arg_idx, drop_trailing);
    }

    let mut out = Vec::with_capacity(prefix.len() + new_body.len() + (source.len() - end));
    out.extend(prefix);
    out.extend(new_body);
    out.extend_from_slice(&source[end..]);
    Some(out)
}

/// `variants(source, name, header)`.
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

    let mut outside = slice(&clean, 0, opening).to_vec();
    outside.push(' ');
    outside.extend_from_slice(&clean[fn_end..]);

    let clean_header = blank(header);
    let ext_re = re_m(&format!(
        r"^([ \t]*)extern[ \t]+{WORD_TYPE}[ \t]*\*[ \t]*({IDENT})[ \t]*;"
    ));

    let mut out: Vec<(Text, Text)> = vec![];
    let mut handled_globals = 0usize;

    for hit in finditer(&ext_re, &clean, 0, fn_start) {
        if handled_globals >= MAX_GLOBALS || out.len() >= MAX_CHILDREN {
            break;
        }
        let ext_start = hit[0].unwrap();
        let ext_end = hit[1].unwrap();
        let ext_indent = st(group(&clean, &hit, 1));
        let g = st(group(&clean, &hit, 2));
        if cs(&g) == name || count_word(&clean_header, &g) > 0 {
            continue;
        }
        // Only rewrite globals whose sole outside mention is their extern declaration.
        if count_word(&outside, &g) != 1 {
            continue;
        }

        // Scan body lines for display-list emission sequences of `g`.
        let mut seqs: Vec<Sequence> = vec![];
        let mut i = 0usize;
        while i < plain.len() {
            if let Some(seq) = try_match_sequence(&lines, &plain, i, &g) {
                i = seq.end_line;
                seqs.push(seq);
            } else {
                i += 1;
            }
        }
        if seqs.is_empty() {
            continue;
        }

        // Verify `g` is not referenced anywhere outside the matched sequences.
        let mut masked_plain = plain.clone();
        for seq in &seqs {
            for line in &mut masked_plain[seq.start_line..seq.end_line] {
                line.clear();
            }
        }
        let remainder: Text = masked_plain.join(&'\n');
        if count_word(&remainder, &g) != 0 {
            continue;
        }

        // Also check `g` is not used inside W0 (and inside W1 only optionally as `&g`).
        let ge = esc(&g);
        let addr_re = re(&format!(r"(?&)\s*{ge}\b"));
        let mut ok = true;
        for seq in &seqs {
            if count_word(&cs(&seq.w0), &g) > 0 {
                ok = false;
                break;
            }
            let w1_chars = cs(&seq.w1);
            let total_w1 = count_word(&w1_chars, &g);
            let addr_w1 = addr_re.find_all(&w1_chars).len();
            if total_w1 != addr_w1 {
                ok = false;
                break;
            }
        }
        if !ok {
            continue;
        }

        handled_globals += 1;
        let record = pick_record_name(source, header);
        let local_name = pick_local_name(&seqs);

        if let Some(v1) = render_variant(
            source,
            opening,
            fn_end,
            ext_start,
            ext_end,
            &ext_indent,
            &g,
            &record,
            &local_name,
            &seqs,
            false,
            false,
        ) {
            if v1 != source && !out.iter().any(|(_, t)| *t == v1) {
                out.push((cs(FAMILY), v1));
            }
        }

        if let Some(v2) = render_variant(
            source,
            opening,
            fn_end,
            ext_start,
            ext_end,
            &ext_indent,
            &g,
            &record,
            &local_name,
            &seqs,
            true,
            false,
        ) {
            if v2 != source && !out.iter().any(|(_, t)| *t == v2) {
                out.push((cs(FAMILY), v2));
            }
        }

        if let Some(v3) = render_variant(
            source,
            opening,
            fn_end,
            ext_start,
            ext_end,
            &ext_indent,
            &g,
            &record,
            &local_name,
            &seqs,
            true,
            true,
        ) {
            if v3 != source && !out.iter().any(|(_, t)| *t == v3) {
                out.push((cs(FAMILY), v3));
            }
        }
    }

    out.truncate(MAX_CHILDREN);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "gbi_word_cursor_block.variants" => Some(list(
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
    fn rewrites_aliased_word_cursor_and_strips_addr_arg_variant() {
        let src = "\
typedef struct {
    s32 w[16];
} Buf64;

s32 helper_addr();
s32 to_phys();
extern u16 gBufIdx;
extern s32 *gDlPtr;
extern s32 gCount[];

void emit_mtx(Buf64 sp)
{
    s32 *temp_v0;
    s32 *sp4C;

    push_mtx(sp);
    temp_v0 = gDlPtr;
    sp4C = temp_v0;
    gDlPtr = temp_v0 + 2;
    *temp_v0 = 0x01020040;
    sp4C[1] = to_phys(helper_addr(&gDlPtr));
    gCount[gBufIdx] += 1;
}
";
        let out = run(src, "emit_mtx", "");
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("typedef union {"));
        assert!(out[0].contains("extern GfxCursorPair *gDlPtr;"));
        assert!(out[0].contains("GfxCursorPair *_g = (GfxCursorPair *)(gDlPtr++);"));
        assert!(out[0].contains("_g->words.w0 = 0x01020040;"));
        assert!(out[0].contains("_g->words.w1 = (unsigned int)(to_phys(helper_addr(&gDlPtr)));"));
        assert!(!out[0].contains("s32 *temp_v0;"));
        assert!(!out[0].contains("s32 *sp4C;"));

        assert!(out[1].contains("_g->words.w1 = (unsigned int)(to_phys(helper_addr()));"));
    }

    #[test]
    fn rewrites_single_pointer_without_alias() {
        let src = "\
extern u32 *gDl;
void emit(u32 addr) {
    u32 *p;
    p = gDl;
    gDl += 2;
    p[0] = 0x06000000;
    p[1] = addr;
}
";
        let out = run(src, "emit", "");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("extern GfxCursorPair *gDl;"));
        assert!(out[0].contains("GfxCursorPair *_g = (GfxCursorPair *)(gDl++);"));
        assert!(out[0].contains("_g->words.w0 = 0x06000000;"));
        assert!(out[0].contains("_g->words.w1 = (unsigned int)(addr);"));
        assert!(!out[0].contains("u32 *p;"));
    }

    #[test]
    fn skips_header_declared_or_extra_used_global() {
        let src = "\
extern s32 *gDl;
void emit(s32 x) {
    s32 *p;
    p = gDl;
    gDl = p + 2;
    *p = 0x01020040;
    p[1] = x;
}
";
        assert!(run(src, "emit", "extern s32 *gDl;\n").is_empty());

        let src_extra = "\
extern s32 *gDl;
void emit(s32 x) {
    s32 *p;
    p = gDl;
    gDl = p + 2;
    *p = 0x01020040;
    p[1] = x;
    use_ptr(gDl);
}
";
        assert!(run(src_extra, "emit", "").is_empty());
    }

    #[test]
    fn rewrites_staged_temp_addr_arg_sequence() {
        let src = "\
s32 osVirtualToPhysical(s32, s32 **);
extern s32 gCurFrameBufferAddr;
extern s32 *gDisplayListPtr;

void func_80220340(void)
{
    s32 temp;
    s32 *p;
    s32 *q;

    p = gDisplayListPtr;
    gDisplayListPtr = p + 2;
    p[0] = 0xBC000006;
    p[1] = 0;
    q = gDisplayListPtr;
    gDisplayListPtr = q + 2;
    q[0] = 0xFF10013F;
    temp = &gDisplayListPtr;
    temp = osVirtualToPhysical(gCurFrameBufferAddr, temp);
    q[1] = temp;
}
";
        let out = run(src, "func_80220340", "");
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("extern GfxCursorPair *gDisplayListPtr;"));
        assert!(out[0].contains("_g->words.w0 = 0xBC000006;"));
        assert!(out[0].contains("_g->words.w0 = 0xFF10013F;"));
        assert!(out[0].contains(
            "_g->words.w1 = (unsigned int)(osVirtualToPhysical(gCurFrameBufferAddr, &gDisplayListPtr));"
        ));
        assert!(!out[0].contains("s32 temp;"));
        assert!(!out[0].contains("s32 *p;"));
        assert!(!out[0].contains("s32 *q;"));

        assert!(out[1].contains("s32 osVirtualToPhysical(s32);"));
        assert!(out[1].contains(
            "_g->words.w1 = (unsigned int)(osVirtualToPhysical(gCurFrameBufferAddr));"
        ));
    }

    #[test]
    fn rewrites_m2c_field_byte_offset_and_trims_trailing_args() {
        let src = "\
s32 osVirtualToPhysical(s32, s32 **, M2C_UNK);
extern s32 gAuxFrameBufferAddr;
extern s32 *gDisplayListPtr;

void func_8022261C(void) {
    s32 *sp2C;
    s32 *temp_v1;
    s32 *temp_v1_2;
    s32 *temp_v1_3;

    temp_v1 = gDisplayListPtr;
    gDisplayListPtr = temp_v1 + 8;
    M2C_FIELD(temp_v1, s32 *, 4) = 0x0F0A4000;
    M2C_FIELD(temp_v1, s32 *, 0) = 0xB900031D;
    temp_v1_2 = gDisplayListPtr;
    gDisplayListPtr = temp_v1_2 + 8;
    M2C_FIELD(temp_v1_2, s32 *, 0) = 0xFF10013F;
    sp2C = temp_v1_2;
    M2C_FIELD(sp2C, s32 *, 4) = osVirtualToPhysical(gAuxFrameBufferAddr, &gDisplayListPtr, 0xE7000000);
    temp_v1_3 = gDisplayListPtr;
    gDisplayListPtr = temp_v1_3 + 8;
    M2C_FIELD(temp_v1_3, s32 *, 4) = 0;
    M2C_FIELD(temp_v1_3, s32 *, 0) = 0xE7000000;
}
";
        let out = run(src, "func_8022261C", "");
        assert_eq!(out.len(), 3);
        assert!(out[2].contains("s32 osVirtualToPhysical(s32);"));
        assert!(out[2].contains("extern GfxCursorPair *gDisplayListPtr;"));
        assert!(out[2].contains("_g->words.w0 = 0xB900031D;"));
        assert!(out[2].contains("_g->words.w1 = (unsigned int)(0x0F0A4000);"));
        assert!(out[2].contains(
            "_g->words.w1 = (unsigned int)(osVirtualToPhysical(gAuxFrameBufferAddr));"
        ));
        assert!(out[2].contains("_g->words.w0 = 0xE7000000;"));
        assert!(!out[2].contains("s32 *sp2C;"));
        assert!(!out[2].contains("s32 *temp_v1;"));
    }

    #[test]
    fn rewrites_byte_cast_cursor_and_register_locals() {
        let src = "\
s32 osVirtualToPhysical(s32, s32 **, s32);
extern s32 gCurFrameBufferAddr;
extern s32 *gDisplayListPtr;

void func_byte_cast(void) {
    register s32 *p;
    register s32 *q;

    p = gDisplayListPtr;
    gDisplayListPtr = (s32 *) ((s8 *) p + 8);
    (*(s32 *)((char *)(p) + 0)) = 0xFF10013F;
    q = p;
p = 0;
    (*(s32 *)((char *)(q) + 4)) = osVirtualToPhysical(gCurFrameBufferAddr, &gDisplayListPtr, 0xE7000000);
}
";
        let out = run(src, "func_byte_cast", "");
        assert_eq!(out.len(), 3);
        assert!(out[2].contains("s32 osVirtualToPhysical(s32);"));
        assert!(out[2].contains("_g->words.w0 = 0xFF10013F;"));
        assert!(out[2].contains(
            "_g->words.w1 = (unsigned int)(osVirtualToPhysical(gCurFrameBufferAddr));"
        ));
        assert!(!out[2].contains("register s32 *p;"));
        assert!(!out[2].contains("register s32 *q;"));
    }
}
