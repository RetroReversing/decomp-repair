//! Rust-only repair: unify an m2c SSA-split MIPS `va_arg` cursor (`((s32)(((s8 *)ap) + 3)) & (~3)`
//! + `t2 = t1 + 4;` + per-branch `t3 = (t2 + 3) & (~3); ... ap = t3 + 4;`) back into a single
//! `char *` cursor updated in place, converting a fake-varargs fixed-parameter signature into
//! `(..., ...)` when needed.
//!
//! Under SGI IDO 5.3 / 7.1 `-O2`, m2c decompiles variadic functions with four fixed parameters
//! (`arg0, arg1, arg2, arg3`), `ap = &arg1;`, and separate `s32 temp_v1_*` locals for each aligned
//! `va_arg` step. Rewriting only the prototype (`variadic_prototype`) fixes the `+8` frame size
//! but regresses register allocation (272 -> 340 on `func_8022FBDC` in Aero Fighters Assault)
//! because the SSA-split temps and `switch (*((s32 *)temp_v1))` keep extra address registers live
//! across the switch. Unifying the cursor into a single `char *` with in-place alignment,
//! capturing the switched `va_arg` value in a local, and advancing `ap += 4` after each argument
//! read drops `func_8022FBDC` from 272 -> 120 in one step (and -> 0 after inlining a branch temp
//! and dropping a redundant 64-bit mask).
//!
//! A `double` read through SGI IRIX `<stdarg.h>`'s `va_arg(ap, double)` is a three-way choice on the cursor's low bits
//! (odd: the float save area, `ap += 7, ap - 22`; halfword: `ap += 10, ap - 40`; else the next 8-byte slot), which m2c
//! writes as an `if (t & 1) { .. } else if (t & 2) { .. } else { .. }` tree over fresh temporaries followed by
//! `*((f64 *) (((char *) r) + (-8)))`. Once the cursor is a `char *`, that tree no longer compiles (`ap & 1` on a
//! pointer), so each such tree is written back as the macro's expression in the read, `((f64 *)(((s32)ap & 1) ?
//! (ap += 7, ap - 22) : ...))[-1]`, and its temporaries go. An N64 audio property setter (IDO 7.1 -O2 -mips2, three
//! `double` properties and one word): the unified child did not compile before; with the arms it scores 800, and
//! home_pointer_narrow_param, byte_row_product_subscript_base_first and switch_default_call_switch_value take it to 0.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "va_arg_cursor_unify",
    families: &["va_arg_cursor_unify"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "va_arg_cursor_unify";

fn find_param_parens(clean: &[char], opening: usize) -> Option<(usize, usize)> {
    let mut i = opening;
    while i > 0 {
        i -= 1;
        if !py_isspace(clean[i]) {
            if clean[i] != ')' {
                return None;
            }
            let rparen = i;
            let mut depth = 1usize;
            while i > 0 {
                i -= 1;
                match clean[i] {
                    ')' => depth += 1,
                    '(' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some((i, rparen));
                        }
                    }
                    _ => {}
                }
            }
            return None;
        }
    }
    None
}

fn split_top_level_commas(chars: &[char]) -> Vec<String> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (i, &c) in chars.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                let s: String = chars[start..i].iter().collect();
                parts.push(s.trim().to_string());
                start = i + 1;
            }
            _ => {}
        }
    }
    let tail: String = chars[start..].iter().collect();
    parts.push(tail.trim().to_string());
    parts
}

fn param_name(param: &str) -> Option<String> {
    let trimmed = param.trim();
    if trimmed.is_empty() || trimmed == "void" || trimmed == "..." {
        return None;
    }
    let head = match trimmed.find('[') {
        Some(idx) => trimmed[..idx].trim_end(),
        None => trimmed,
    };
    let end = head.len();
    let mut start = end;
    for (idx, c) in head.char_indices().rev() {
        if c.is_ascii_alphanumeric() || c == '_' {
            start = idx;
        } else {
            break;
        }
    }
    if start == end {
        return None;
    }
    let name = &head[start..end];
    if name.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(name.to_string())
}

fn word_count(text: &[char], ident: &str) -> usize {
    re(&format!(r"\b{ident}\b")).find_all(text).len()
}

fn pick_fresh_name(body: &[char], base: &str) -> String {
    if word_count(body, base) == 0 {
        return base.to_string();
    }
    for idx in 1..100 {
        let cand = format!("{base}_{idx}");
        if word_count(body, &cand) == 0 {
            return cand;
        }
    }
    format!("{base}_tmp")
}

/// Replace whole-word occurrences of `from` with `to` in `text`.
fn replace_word(text: &str, from: &str, to: &str) -> String {
    let chars = cs(text);
    let pat = re(&format!(r"\b{from}\b"));
    let hits = pat.find_all(&chars);
    if hits.is_empty() {
        return text.to_string();
    }
    let edits: Vec<Edit> = hits
        .into_iter()
        .map(|h| {
            let (s, e) = span(&h, 0);
            (s, e, cs(to))
        })
        .collect();
    edit(&chars, &edits).into_iter().collect()
}

/// Rewrite a single `va_arg` SSA chain in `body_str`. Returns `Some(new_body_str)` if any
/// alignment/step chain was unified.
fn unify_body(body_str: &str, cursor: &str, tag_name: &str) -> Option<String> {
    let body_chars = cs(body_str);

    // Match the primary alignment statement:
    //   t_align = ((s32) (((s8 *) cursor) + 3)) & (~3);
    // or simpler forms like:
    //   t_align = ((s32)(cursor + 3)) & ~3;
    let align1_pat = re_m(&format!(
        r"^([ \t]*)({IDENT})[ \t]*=[ \t]*\(*[ \t]*\([ \t]*(?:s32|u32|int)[ \t]*\)[ \t]*\(*[ \t]*(?:\([ \t]*(?:s8|u8|char)[ \t]*\*[ \t]*\)[ \t]*)?\(*[ \t]*{cursor}[ \t]*\)*[ \t]*\+[ \t]*3[ \t]*\)*[ \t]*&[ \t]*\(*[ \t]*~[ \t]*3[ \t]*\)*[ \t]*;[ \t]*$"
    ));
    let align1_hits = align1_pat.find_all(&body_chars);
    if align1_hits.len() != 1 {
        return None;
    }
    let a1_hit = &align1_hits[0];
    let indent: String = group(&body_chars, a1_hit, 1).iter().collect();
    let t_align: String = group(&body_chars, a1_hit, 2).iter().collect();
    if t_align == cursor {
        return None;
    }

    // Match the post-alignment +4 step: `t_next = t_align + 4;`
    let step1_pat = re_m(&format!(
        r"^[ \t]*({IDENT})[ \t]*=[ \t]*{t_align}[ \t]*\+[ \t]*4[ \t]*;[ \t]*\r?\n?"
    ));
    let step1_hits = step1_pat.find_all(&body_chars);
    if step1_hits.len() != 1 {
        return None;
    }
    let s1_hit = &step1_hits[0];
    let t_next: String = group(&body_chars, s1_hit, 1).iter().collect();
    if t_next == cursor || t_next == t_align {
        return None;
    }

    // Match secondary alignment steps from `t_next`: `t_k = (t_next + 3) & (~3);`
    let align2_pat = re_m(&format!(
        r"^([ \t]*)({IDENT})[ \t]*=[ \t]*\(*[ \t]*{t_next}[ \t]*\+[ \t]*3[ \t]*\)*[ \t]*&[ \t]*\(*[ \t]*~[ \t]*3[ \t]*\)*[ \t]*;[ \t]*$"
    ));
    let align2_hits = align2_pat.find_all(&body_chars);
    if align2_hits.is_empty() {
        return None;
    }

    let mut secondary_temps: BTreeSet<String> = BTreeSet::new();
    for h in &align2_hits {
        let tk: String = group(&body_chars, h, 2).iter().collect();
        if tk != cursor {
            secondary_temps.insert(tk);
        }
    }

    // Check if `*((s32 *) t_align)` is read (e.g. inside `switch(...)` and `default:`).
    let deref_align_pat = re(&format!(
        r"\*\s*\(\s*\(\s*(?:s32|u32|int)\s*\*\s*\)\s*{t_align}\s*\)|\*\s*\(\s*(?:s32|u32|int)\s*\*\s*\)\s*{t_align}\b"
    ));
    let has_align_deref = !deref_align_pat.find_all(&body_chars).is_empty();

    let mut work = body_str.to_string();

    // 1. Replace `t_align = ...;` with in-place alignment (+ tag load + `cursor += 4;`).
    {
        let wchars = cs(&work);
        let hits = align1_pat.find_all(&wchars);
        if hits.len() != 1 {
            return None;
        }
        let (a0, a1) = span(&hits[0], 0);
        let repl = if has_align_deref {
            format!(
                "{indent}{cursor} = (char *)(((s32){cursor} + 3) & (~3));\n\
                 {indent}{tag_name} = *((s32 *){cursor});\n\
                 {indent}{cursor} += 4;"
            )
        } else {
            format!(
                "{indent}{cursor} = (char *)(((s32){cursor} + 3) & (~3));\n\
                 {indent}{cursor} += 4;"
            )
        };
        work = edit(&wchars, &[(a0, a1, cs(&repl))]).into_iter().collect();
    }

    // 2. Remove `t_next = t_align + 4;`.
    {
        let wchars = cs(&work);
        let hits = step1_pat.find_all(&wchars);
        if hits.len() == 1 {
            let (s0, s1) = span(&hits[0], 0);
            work = edit(&wchars, &[(s0, s1, vec![])]).into_iter().collect();
        }
    }

    // 3. Replace `*((s32 *) t_align)` with `tag_name`.
    if has_align_deref {
        let wchars = cs(&work);
        let hits = deref_align_pat.find_all(&wchars);
        let edits: Vec<Edit> = hits
            .into_iter()
            .map(|h| {
                let (d0, d1) = span(&h, 0);
                (d0, d1, cs(tag_name))
            })
            .collect();
        work = edit(&wchars, &edits).into_iter().collect();
    }

    // 4. For each secondary alignment `t_k = (t_next + 3) & (~3);`, rewrite it to
    //    `cursor = (char *)(((s32)cursor + 3) & (~3));`.
    {
        let wchars = cs(&work);
        let hits = align2_pat.find_all(&wchars);
        let edits: Vec<Edit> = hits
            .into_iter()
            .map(|h| {
                let ind: String = group(&wchars, &h, 1).iter().collect();
                let (h0, h1) = span(&h, 0);
                let repl = format!("{ind}{cursor} = (char *)(((s32){cursor} + 3) & (~3));");
                (h0, h1, cs(&repl))
            })
            .collect();
        work = edit(&wchars, &edits).into_iter().collect();
    }

    // 5. Rewrite `cursor = t_k + 4;` (and handle the m2c order where `cursor = t_k + 4;` appears
    //    immediately before a single statement reading `t_k`: swap them so `cursor += 4;` runs
    //    after the read of `cursor`).
    let mut step_temps: BTreeSet<String> = secondary_temps.clone();
    step_temps.insert(t_next.clone());
    for tk in &step_temps {
        // First handle `cursor = tk + 4;\n<next stmt mentioning tk>;` -> swap and turn into `cursor += 4;`.
        let pre_step_pat = re_m(&format!(
            r"^([ \t]*){cursor}[ \t]*=[ \t]*(?:\([ \t]*(?:char|s8|u8|s32)[ \t]*\*[ \t]*\)[ \t]*)?\(?[ \t]*{tk}[ \t]*\+[ \t]*4[ \t]*\)?[ \t]*;[ \t]*\r?\n([ \t]*[^\n]*\b{tk}\b[^\n]*;[ \t]*)$"
        ));
        loop {
            let wchars = cs(&work);
            let hits = pre_step_pat.find_all(&wchars);
            if hits.is_empty() {
                break;
            }
            let h = &hits[0];
            let ind: String = group(&wchars, h, 1).iter().collect();
            let next_line: String = group(&wchars, h, 2).iter().collect();
            let (h0, h1) = span(h, 0);
            let repl = format!("{next_line}\n{ind}{cursor} += 4;");
            work = edit(&wchars, &[(h0, h1, cs(&repl))]).into_iter().collect();
        }

        // Now replace any remaining `cursor = tk + 4;` with `cursor += 4;`.
        let post_step_pat = re_m(&format!(
            r"^([ \t]*){cursor}[ \t]*=[ \t]*(?:\([ \t]*(?:char|s8|u8|s32)[ \t]*\*[ \t]*\)[ \t]*)?\(?[ \t]*{tk}[ \t]*\+[ \t]*4[ \t]*\)?[ \t]*;[ \t]*$"
        ));
        let wchars = cs(&work);
        let hits = post_step_pat.find_all(&wchars);
        if !hits.is_empty() {
            let edits: Vec<Edit> = hits
                .into_iter()
                .map(|h| {
                    let ind: String = group(&wchars, &h, 1).iter().collect();
                    let (h0, h1) = span(&h, 0);
                    (h0, h1, cs(&format!("{ind}{cursor} += 4;")))
                })
                .collect();
            work = edit(&wchars, &edits).into_iter().collect();
        }
    }

    // 6. Replace remaining value uses of each eliminated secondary temp (and `t_next`) with `cursor`,
    //    after removing their scalar declarations.
    let mut removed_temps: BTreeSet<String> = secondary_temps;
    removed_temps.insert(t_align);
    removed_temps.insert(t_next);

    for tk in &removed_temps {
        let decl_pat = re_m(&format!(
            r"^[ \t]*(?:s32|u32|int)[ \t]+{tk}[ \t]*;[ \t]*\r?\n?"
        ));
        let wchars = cs(&work);
        let hits = decl_pat.find_all(&wchars);
        if hits.len() == 1 {
            let (d0, d1) = span(&hits[0], 0);
            work = edit(&wchars, &[(d0, d1, vec![])]).into_iter().collect();
        }
        work = replace_word(&work, tk, cursor);
    }

    // 7. Retype `cursor`'s declaration to `char *cursor;` and insert `s32 tag_name;` right after it.
    let cursor_decl_pat = re_m(&format!(
        r"^([ \t]*)(?:[A-Za-z_]\w*[ \t]+)+\*[ \t]*{cursor}[ \t]*;[ \t]*$"
    ));
    {
        let wchars = cs(&work);
        let hits = cursor_decl_pat.find_all(&wchars);
        if hits.len() != 1 {
            return None;
        }
        let h = &hits[0];
        let ind: String = group(&wchars, h, 1).iter().collect();
        let (d0, d1) = span(h, 0);
        let repl = if has_align_deref {
            format!("{ind}char *{cursor};\n{ind}s32 {tag_name};")
        } else {
            format!("{ind}char *{cursor};")
        };
        work = edit(&wchars, &[(d0, d1, cs(&repl))]).into_iter().collect();
    }

    let work = rewrite_double_arms(&work, cursor);

    if work == body_str {
        None
    } else {
        Some(work)
    }
}

fn word_at(t: &[char], i: usize, w: &str) -> bool {
    let w: Vec<char> = w.chars().collect();
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    i + w.len() <= t.len()
        && t[i..i + w.len()] == w[..]
        && (i == 0 || !ident(t[i - 1]))
        && (i + w.len() == t.len() || !ident(t[i + w.len()]))
}

fn skip_ws(t: &[char], mut i: usize) -> usize {
    while i < t.len() && t[i].is_whitespace() {
        i += 1;
    }
    i
}

/// The index just past the bracket that closes the one at `i`, skipping string and character literals.
fn skip_balanced(t: &[char], mut i: usize) -> Option<usize> {
    let mut depth = 0usize;
    while i < t.len() {
        match t[i] {
            '"' | '\'' => {
                let q = t[i];
                i += 1;
                while i < t.len() && t[i] != q {
                    if t[i] == '\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// The index just past the statement starting at `i` (an `if` with its `else` chain, a block, a `do .. while`, or a
/// plain statement up to its `;`).
fn statement_end(t: &[char], i: usize) -> Option<usize> {
    let i = skip_ws(t, i);
    if i >= t.len() {
        return None;
    }
    if word_at(t, i, "if") {
        let j = skip_ws(t, i + 2);
        if t.get(j) != Some(&'(') {
            return None;
        }
        let end = statement_end(t, skip_balanced(t, j)?)?;
        let k = skip_ws(t, end);
        if word_at(t, k, "else") {
            return statement_end(t, k + 4);
        }
        return Some(end);
    }
    if t[i] == '{' {
        return skip_balanced(t, i);
    }
    if word_at(t, i, "do") {
        let k = skip_ws(t, statement_end(t, i + 2)?);
        if !word_at(t, k, "while") {
            return None;
        }
        let j = skip_ws(t, k + 5);
        if t.get(j) != Some(&'(') {
            return None;
        }
        let k = skip_ws(t, skip_balanced(t, j)?);
        return (t.get(k) == Some(&';')).then_some(k + 1);
    }
    let mut j = i;
    while j < t.len() {
        match t[j] {
            ';' => return Some(j + 1),
            '(' | '[' => j = skip_balanced(t, j)?,
            '{' | '}' => return None,
            _ => j += 1,
        }
    }
    None
}

/// Write each m2c tree of IRIX `va_arg(ap, double)` (above) back as the macro's expression in its read.
fn rewrite_double_arms(body: &str, cursor: &str) -> String {
    let read_pat = re(&format!(
        r"\*\s*\(\s*\(\s*(?:f64|double)\s*\*\s*\)\s*\(\s*\(\s*\(\s*(?:char|s8|u8)\s*\*\s*\)\s*({IDENT})\s*\)\s*(?:\+\s*\(\s*-\s*8\s*\)|-\s*8)\s*\)\s*\)"
    ));
    let if_pat = re(r"\bif\s*\(");
    let c = cursor;
    let needed = [
        re(&format!(r"\b{c}\s*\+\s*7\b")),
        re(r"\b(?:0[xX]16|22)\b"),
        re(&format!(r"\b{c}\s*\+\s*(?:0[xX][aA]|10)\b")),
        re(r"\b(?:0[xX]28|40)\b"),
        re(r"~\s*7\b"),
        re(r"\+\s*8\b"),
    ];
    let assigned = re(&format!(r"({IDENT})\s*=(?!=)"));
    let macro_text = format!(
        "((f64 *)(((s32){c} & 1) ? ({c} += 7, {c} - 22) : (((s32){c} & 2) ? ({c} += 10, {c} - 40) : \
         ({c} = (char *)((((s32){c} + 7) & ~7) + 8)))))[-1]"
    );
    let mut work = body.to_string();
    let mut skip = 0usize;
    for _ in 0..16 {
        let t = cs(&work);
        let reads = read_pat.find_all(&t);
        let mut done = false;
        for (n, hit) in reads.iter().enumerate().skip(skip) {
            let (rs, rend) = span(hit, 0);
            let r: String = group(&t, hit, 1).iter().collect();
            let starts: Vec<usize> = if_pat.find_all(&t).iter().map(|h| span(h, 0).0).filter(|&s| s < rs).collect();
            for &s in starts.iter().rev().take(8) {
                let Some(e) = statement_end(&t, s) else { continue };
                if e > rs || t[e..rs].iter().any(|&ch| ch == ';' || ch == '}') {
                    continue;
                }
                let blk = &t[s..e];
                let cond_end = skip_balanced(blk, 2 + blk[2..].iter().position(|&ch| ch == '(').unwrap_or(0));
                let Some(cond_end) = cond_end else { continue };
                if word_count(&blk[..cond_end], c) == 0 || needed.iter().any(|p| p.find_all(blk).is_empty()) {
                    continue;
                }
                let mut temps: BTreeSet<String> = BTreeSet::new();
                for h in assigned.find_all(blk) {
                    let name: String = group(blk, &h, 1).iter().collect();
                    if name != c {
                        temps.insert(name);
                    }
                }
                if !temps.contains(&r) {
                    continue;
                }
                // The tree's temporaries are named nowhere else but in their declaration (and `r` in the read).
                let mut edits: Vec<Edit> = Vec::new();
                let mut ok = true;
                for name in &temps {
                    let decl = re_m(&format!(r"^[ \t]*[A-Za-z_][\w \t]*\**[ \t]*\b{name}[ \t]*;[ \t]*\r?\n?"));
                    let decls = decl.find_all(&t);
                    let outside = re(&format!(r"\b{name}\b"))
                        .find_all(&t)
                        .iter()
                        .filter(|h| {
                            let (a, _) = span(h, 0);
                            !(s..e).contains(&a)
                                && !(rs..rend).contains(&a)
                                && !decls.iter().any(|d| (span(d, 0).0..span(d, 0).1).contains(&a))
                        })
                        .count();
                    if outside != 0 || decls.len() > 1 {
                        ok = false;
                        break;
                    }
                    if let Some(d) = decls.first() {
                        let (a, b) = span(d, 0);
                        edits.push((a, b, vec![]));
                    }
                }
                if !ok {
                    continue;
                }
                // Remove the tree with its line's indent and the line break after it.
                let mut a = s;
                while a > 0 && (t[a - 1] == ' ' || t[a - 1] == '\t') {
                    a -= 1;
                }
                if a > 0 && t[a - 1] != '\n' {
                    a = s;
                }
                let mut b = e;
                while b < t.len() && (t[b] == ' ' || t[b] == '\t') {
                    b += 1;
                }
                if b < t.len() && t[b] == '\n' {
                    b += 1;
                }
                edits.push((a, b, vec![]));
                edits.push((rs, rend, cs(&macro_text)));
                work = edit(&t, &edits).into_iter().collect();
                done = true;
                break;
            }
            if done {
                break;
            }
            skip = n + 1;
        }
        if !done {
            break;
        }
    }
    work
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let Some((lparen, rparen)) = find_param_parens(clean, part.opening) else {
        return vec![];
    };
    let param_slice = &clean[lparen + 1..rparen];
    let param_str: String = param_slice.iter().collect();
    let already_variadic = param_str.contains("...");

    let body_base = part.opening + 1;
    let body_end = part.end.saturating_sub(1);
    if body_base >= body_end || body_end > clean.len() {
        return vec![];
    }
    let body = &clean[body_base..body_end];
    let body_str: String = source[body_base..body_end].iter().collect();

    let mut header_edits: Vec<Edit> = Vec::new();
    let mut work_body = body_str.clone();
    let cursor_name: String;

    if !already_variadic {
        let params = split_top_level_commas(param_slice);
        if params.len() < 2 {
            return vec![];
        }
        let mut names = Vec::with_capacity(params.len());
        for p in &params {
            let Some(n) = param_name(p) else {
                return vec![];
            };
            names.push(n);
        }

        // Find the first parameter `names[k]` used only as `cursor = &names[k];` (with later params unused).
        let mut found: Option<(usize, String)> = None;
        for k in 1..names.len() {
            let init_pat = re_m(&format!(
                r"^[ \t]*({IDENT})[ \t]*=[ \t]*(?:\([ \t]*[A-Za-z_]\w*[ \t]*\*[ \t]*\)[ \t]*)?&[ \t]*{}\b[ \t]*;[ \t]*$",
                names[k]
            ));
            let hits = init_pat.find_all(body);
            if hits.len() != 1 {
                continue;
            }
            if word_count(body, &names[k]) != 1 {
                continue;
            }
            if (k + 1..names.len()).any(|j| word_count(body, &names[j]) != 0) {
                continue;
            }
            let cur: String = group(body, &hits[0], 1).iter().collect();
            found = Some((k, cur));
            break;
        }
        let Some((k, cur)) = found else {
            return vec![];
        };
        cursor_name = cur;
        let last_fixed = &names[k - 1];
        let new_params = format!("{}, ...", params[..k].join(", "));
        header_edits.push((lparen + 1, rparen, cs(&new_params)));

        // Replace `cursor = &names[k];` with `cursor = (char *)(&last_fixed + 1);`.
        let init_pat = re_m(&format!(
            r"^([ \t]*){cursor_name}[ \t]*=[ \t]*(?:\([ \t]*[A-Za-z_]\w*[ \t]*\*[ \t]*\)[ \t]*)?&[ \t]*{}\b[ \t]*;[ \t]*$",
            names[k]
        ));
        let wchars = cs(&work_body);
        let hits = init_pat.find_all(&wchars);
        if hits.len() != 1 {
            return vec![];
        }
        let ind: String = group(&wchars, &hits[0], 1).iter().collect();
        let (h0, h1) = span(&hits[0], 0);
        let repl = format!("{ind}{cursor_name} = (char *)(&{last_fixed} + 1);");
        work_body = edit(&wchars, &[(h0, h1, cs(&repl))]).into_iter().collect();
    } else {
        // Already variadic: find `cursor = ...(&p + 1)...;`.
        let init_pat = re_m(&format!(
            r"^([ \t]*)({IDENT})[ \t]*=[ \t]*[^;\n]*\(&[ \t]*{IDENT}[ \t]*\+[ \t]*1\)[ \t]*;[ \t]*$"
        ));
        let hits = init_pat.find_all(body);
        if hits.len() != 1 {
            return vec![];
        }
        cursor_name = group(body, &hits[0], 2).iter().collect();
        // Ensure the initializer casts to `(char *)`.
        let wchars = cs(&work_body);
        let whits = init_pat.find_all(&wchars);
        if whits.len() == 1 {
            let line: String = wchars[span(&whits[0], 0).0..span(&whits[0], 0).1]
                .iter()
                .collect();
            if !line.contains("(char *)") {
                if let Some(eq) = line.find('=') {
                    let new_line = format!("{}= (char *){}", &line[..eq], line[eq + 1..].trim_start());
                    let (h0, h1) = span(&whits[0], 0);
                    work_body = edit(&wchars, &[(h0, h1, cs(&new_line))]).into_iter().collect();
                }
            }
        }
    }

    let tag_name = pick_fresh_name(body, "__va_tag");
    let Some(new_body) = unify_body(&work_body, &cursor_name, &tag_name) else {
        return vec![];
    };

    header_edits.push((body_base, body_end, cs(&new_body)));
    vec![(cs(FAMILY), edit(source, &header_edits))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "va_arg_cursor_unify.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_string(slice: &[char]) -> String {
        slice.iter().collect()
    }

    #[test]
    fn unifies_m2c_va_arg_switch_loop() {
        let src = cs(
            "void func_8022FBDC(s32 arg0, s32 arg1, s32 arg2, s32 arg3)\n\
             {\n\
             \x20 s32 *var_v1;\n\
             \x20 s32 temp_v1;\n\
             \x20 s32 temp_v1_2;\n\
             \x20 s32 temp_v1_3;\n\
             \x20 s32 temp_v1_4;\n\
             \x20 void *temp_v0;\n\
             \x20 temp_v0 = func_8022FB4C();\n\
             \x20 var_v1 = &arg1;\n\
             \x20 if (temp_v0 == NULL)\n\
             \x20 {\n\
             \x20   func_80231A24(sFmt, arg0);\n\
             \x20   return;\n\
             \x20 }\n\
             \x20 loop_3:\n\
             \x20 temp_v1 = ((s32) (((s8 *) var_v1) + 3)) & (~3);\n\
             \x20 temp_v1_2 = temp_v1 + 4;\n\
             \x20 switch ((*((s32 *) temp_v1)))\n\
             \x20 {\n\
             \x20   case 0:\n\
             \x20     break;\n\
             \x20   case 1:\n\
             \x20     temp_v1_3 = (temp_v1_2 + 3) & (~3);\n\
             \x20     var_v1 = temp_v1_3 + 4;\n\
             \x20     *((s32 *) (((char *) temp_v0) + 0x1C)) = (s32) (*((s32 *) temp_v1_3));\n\
             \x20     goto loop_3;\n\
             \x20   case 2:\n\
             \x20     temp_v1_4 = (temp_v1_2 + 3) & (~3);\n\
             \x20     *((s32 *) (((char *) temp_v0) + 0x1C)) &= ~(1 << (*((s32 *) temp_v1_4)));\n\
             \x20     var_v1 = temp_v1_4 + 4;\n\
             \x20     goto loop_3;\n\
             \x20   default:\n\
             \x20     func_80231A24(sFmt2, (0, *((s32 *) temp_v1)));\n\
             \x20     break;\n\
             \x20 }\n\
             }\n",
        );
        let res = variants(&src, &cs("func_8022FBDC"));
        assert_eq!(res.len(), 1);
        assert_eq!(to_string(&res[0].0), FAMILY);
        let out = to_string(&res[0].1);
        assert!(out.contains("void func_8022FBDC(s32 arg0, ...)"), "{out}");
        assert!(out.contains("char *var_v1;"), "{out}");
        assert!(out.contains("s32 __va_tag;"), "{out}");
        assert!(out.contains("var_v1 = (char *)(&arg0 + 1);"), "{out}");
        assert!(out.contains("__va_tag = *((s32 *)var_v1);"), "{out}");
        assert!(out.contains("switch ((__va_tag))") || out.contains("switch (__va_tag)"), "{out}");
        assert!(out.contains("func_80231A24(sFmt2, (0, __va_tag));"), "{out}");
        // Case 1 must read var_v1 BEFORE incrementing var_v1 += 4.
        let read_pos = out.find("= (s32) (*((s32 *) var_v1));").expect("case 1 read");
        let inc_pos = out[read_pos..].find("var_v1 += 4;").expect("case 1 inc after read");
        assert!(inc_pos > 0);
        assert!(!out.contains("temp_v1_2"), "{out}");
        assert!(!out.contains("temp_v1_3"), "{out}");
        assert!(!out.contains("temp_v1_4"), "{out}");
    }

    #[test]
    fn writes_irix_double_arms_back_as_the_macro() {
        let src = cs(
            "void f(s32 arg0, s32 arg1, s32 arg2, s32 arg3)\n\
             {\n\
             \x20 s32 *var_a0;\n\
             \x20 s32 *var_v0;\n\
             \x20 s32 *var_v1;\n\
             \x20 s32 *var_v1_2;\n\
             \x20 s32 temp_v0;\n\
             \x20 s32 temp_v0_2;\n\
             \x20 s32 temp_v0_3;\n\
             \x20 u32 temp_a1;\n\
             \x20 var_v0 = &arg1;\n\
             \x20 loop_3:\n\
             \x20 temp_v0 = ((s32) (((s8 *) var_v0) + 3)) & (~3);\n\
             \x20 temp_a1 = *((u32 *) temp_v0);\n\
             \x20 temp_v0_2 = temp_v0 + 4;\n\
             \x20 switch (temp_a1)\n\
             \x20 {\n\
             \x20   case 1:\n\
             \x20     if (temp_v0_2 & 1)\n\
             \x20   {\n\
             \x20     var_v0 = temp_v0_2 + 7;\n\
             \x20     var_v1 = var_v0 - 0x16;\n\
             \x20   }\n\
             \x20   else\n\
             \x20   {\n\
             \x20     if (temp_v0_2 & 2)\n\
             \x20     {\n\
             \x20       var_v0 = temp_v0_2 + 0xA;\n\
             \x20       var_a0 = var_v0 - 0x28;\n\
             \x20     }\n\
             \x20     else\n\
             \x20     {\n\
             \x20       var_v0 = ((temp_v0_2 + 7) & (~7)) + 8;\n\
             \x20       var_a0 = var_v0;\n\
             \x20     }\n\
             \x20     var_v1 = var_a0;\n\
             \x20   }\n\
             \x20     G0 = (f32) (*((f64 *) (((char *) var_v1) + (-8))));\n\
             \x20     goto loop_3;\n\
             \x20   case 2:\n\
             \x20     if ((temp_v0_2 & ((long long) 1)) & 0xFFu)\n\
             \x20   {\n\
             \x20     var_v0 = temp_v0_2 + 7;\n\
             \x20     do\n\
             \x20     {\n\
             \x20       var_v1_2 = var_v0 - 0x16;\n\
             \x20     }\n\
             \x20     while (0);\n\
             \x20   }\n\
             \x20   else\n\
             \x20     if (temp_v0_2 & 2)\n\
             \x20   {\n\
             \x20     var_v0 = temp_v0_2 + 0xA;\n\
             \x20     var_v1_2 = var_v0 - 0x28;\n\
             \x20   }\n\
             \x20   else\n\
             \x20   {\n\
             \x20     var_v0 = ((temp_v0_2 + 7) & (~7)) + 8;\n\
             \x20     var_v1_2 = var_v0;\n\
             \x20   }\n\
             \x20     if (1)\n\
             \x20   {\n\
             \x20     G1 = (f32) (*((f64 *) (((char *) var_v1_2) + (-8))));\n\
             \x20     goto loop_3;\n\
             \x20   }\n\
             \x20   case 8:\n\
             \x20     temp_v0_3 = (temp_v0_2 + 3) & (~3);\n\
             \x20     var_v0 = temp_v0_3 + 4;\n\
             \x20     G2 = (s32) (*((s32 *) temp_v0_3));\n\
             \x20     goto loop_3;\n\
             \x20   default:\n\
             \x20     break;\n\
             \x20 }\n\
             }\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let out = to_string(&res[0].1);
        let arm = "((f64 *)(((s32)var_v0 & 1) ? (var_v0 += 7, var_v0 - 22) : (((s32)var_v0 & 2) ? \
                   (var_v0 += 10, var_v0 - 40) : (var_v0 = (char *)((((s32)var_v0 + 7) & ~7) + 8)))))[-1]";
        assert!(out.contains(&format!("G0 = (f32) ({arm});")), "{out}");
        assert!(out.contains(&format!("G1 = (f32) ({arm});")), "{out}");
        assert!(out.contains("void f(s32 arg0, ...)"), "{out}");
        assert!(out.contains("char *var_v0;"), "{out}");
        // The trees and their temporaries are gone; the cursor is never tested as a pointer.
        for gone in ["var_v1", "var_a0", "var_v1_2", "if (var_v0", "0x16", "while (0)"] {
            assert!(!out.contains(gone), "{gone}: {out}");
        }
    }

    #[test]
    fn keeps_a_double_tree_whose_temporary_is_read_elsewhere() {
        let t = "  char *ap;\n  s32 *r;\n  if (ap & 1)\n  {\n    ap = ap + 7;\n    r = ap - 0x16;\n  }\n  else\n  {\n    if (ap & 2)\n    {\n      ap = ap + 0xA;\n      r = ap - 0x28;\n    }\n    else\n    {\n      ap = ((ap + 7) & (~7)) + 8;\n      r = ap;\n    }\n  }\n  x = (f32) (*((f64 *) (((char *) r) + (-8))));\n  y = r;\n";
        assert_eq!(rewrite_double_arms(t, "ap"), t);
        let ok = t.replace("  y = r;\n", "");
        let out = rewrite_double_arms(&ok, "ap");
        assert!(out.starts_with("  char *ap;\n  x = (f32) (((f64 *)"), "{out}");
    }

    #[test]
    fn skips_non_va_arg_function() {
        let src = cs(
            "void f(s32 arg0, s32 arg1) {\n\
             \x20   s32 *p = &arg1;\n\
             \x20   *p = arg0;\n\
             }\n",
        );
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
