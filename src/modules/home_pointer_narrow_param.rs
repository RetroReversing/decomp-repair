//! Rust-only repair: `int *__repair_homeN = &argN;` or big-endian narrow-offset home pointer
//! (`u8 *p = (u8 *)&arg0 + 3;`) scaffolding replaced by a narrower parameter type.
//!
//! A repair that must read a narrow parameter through memory declares a home pointer to it (`int *__repair_home1 =
//! &arg1;`, reads `*__repair_home1`) or a big-endian low-byte/low-halfword pointer (`u8 *p; p = (u8 *)&arg0 + 3;`
//! with `*p = temp;` and `*p` reads). Taking a parameter's address forces a stack home for it, so the frame grows
//! or registers misallocate (`$v0` vs `$a2` in IDO 7.1 -O2). The game's C simply declared the parameter `u8` or
//! `s16`: the callee reads it with the narrow load and no address is taken.
//!
//! Cases:
//! - An N64 UI handler (IDO 7.1 -O2) whose byte flag arrived as `s32 arg1` behind a `__repair_home1` pointer:
//!   narrowing it to `u8` and dropping the home cut the frame by 16 bytes and the score from 142 to 23.
//! - An N64 audio voice-stop function (IDO 7.1 -O2) whose `s32 arg0` had `u8 *p; p = (u8 *)&arg0 + 3;`,
//!   `temp_a2 = arg0 & 0xFF;`, `*p = temp_a2;` and `*p` reads at score 50: narrowing alone regressed to 270, while
//!   dropping the home pointer, narrowing `arg0` to `u8`, and inlining `temp_a2` together went 50 -> 0.
//!
//! - An N64 C++ method (`func_802D17B8`, IDO 5.3 -O2) whose `u8 arg1` arrived as `s32 arg1` behind
//!   `int *__repair_home1 = &arg1;` and was passed as `func_80320CFC(arg0, (*__repair_home1) & 0xFF)` with a wide
//!   callee prototype `s32 func_80320CFC(void *, s32);` at score 10: dropping the home and narrowing `arg1` alone
//!   regressed 10 -> 35, while also dropping `& 0xFF` and narrowing the callee's prototype parameter to `u8` went
//!   10 -> 0.
//!
//! Every use of the home must be a dereference (`*home`, `(*home)` or `home[0]`) or a redundant store of the
//! parameter (or its masked local) back into the home slot; anything else keeps the scaffolding.
//! The narrow type is a guess for `__repair_homeN`, so the mask the reads carry (`& 0xFF`, `& 0xFFFF`) orders the
//! variants. For narrow-offset pointers, the pointer's own type decides the primary narrow parameter type.
use super::aero_text::{indent_of, is_ident, text};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "home_pointer_narrow_param",
    families: &["home_pointer_narrow_param"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "home_pointer_narrow_param";
const WIDE: [&str; 4] = ["s32", "int", "u32", "unsigned int"];

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body_from = part.opening;
    let decl = re(r"[ \t]*(?:int|s32)\s*\*\s*(__repair_home\d+)\s*=\s*&\s*([A-Za-z_]\w*)\s*;[ \t]*\n?");
    let mut out = vec![];
    for m in finditer(&decl, clean, body_from, part.end) {
        let (home, param) = (text(clean, m[2].unwrap(), m[3].unwrap()), text(clean, m[4].unwrap(), m[5].unwrap()));
        let _ = (group(clean, &m, 0), is_ident(&home), indent_of(clean, m[0].unwrap()));
        // the parameter's own declaration in the signature
        let head = text(clean, 0, body_from);
        let sig_at = head.rfind(&format!("{}(", text(name, 0, name.len()))).unwrap_or(0);
        let ptn = re(&format!(r"\b({})\s+{}\b", WIDE.join("|"), param));
        let head_chars = cs(&head);
        let Some(pm) = finditer(&ptn, &head_chars, sig_at, head_chars.len()).last().cloned() else { continue };
        let (ts, te) = (pm[2].unwrap(), pm[3].unwrap());
        // every other mention of the home is a dereference
        let mention = re(&format!(r"(\(\s*\*\s*{h}\s*\)|\*\s*{h}\b|\b{h}\s*\[\s*0\s*\])|\b{h}\b", h = home));
        let mut edits = vec![(m[0].unwrap(), m[1].unwrap(), vec![])];
        let mut clean_uses = true;
        for u in finditer(&mention, clean, body_from, part.end) {
            if u[0].unwrap() >= m[0].unwrap() && u[1].unwrap() <= m[1].unwrap() {
                continue;
            }
            if u[2].is_none() {
                clean_uses = false;
                break;
            }
            edits.push((u[0].unwrap(), u[1].unwrap(), cs(&param)));
        }
        if !clean_uses || edits.len() < 2 {
            continue;
        }
        let body = text(clean, body_from, part.end);
        let mut order = vec!["u8", "s8", "u16", "s16"];
        if body.contains("0xFFFF") && !body.contains("0xFF)") && !body.contains("0xFF;") {
            order = vec!["u16", "s16", "u8", "s8"];
        }
        // the home dropped alone: right when every read is by value and the parameter's type was already the game's
        out.push((cs(FAMILY), edit(source, &edits)));
        for narrow in order {
            let mut all = edits.clone();
            all.push((ts, te, cs(narrow)));
            out.push((cs(FAMILY), edit(source, &all)));
        }
        // Combined child: drop home + narrow param + inline redundant masked temp (`temp = (*__repair_homeN) & 0xFF;`).
        let primary_mask = if body.contains("0xFFFF") && !body.contains("0xFF)") && !body.contains("0xFF;") {
            ("u16", "0xFFFF")
        } else {
            ("u8", "0xFF")
        };
        if let Some((tname, tdrop)) = find_home_masked_temp(clean, body_from, part.end, &home, &param, primary_mask.1) {
            let mut combined: Vec<(usize, usize, Vec<char>)> = vec![(m[0].unwrap(), m[1].unwrap(), vec![]), (ts, te, cs(primary_mask.0))];
            for &(s, e) in &tdrop {
                combined.push((s, e, vec![]));
            }
            for &(us, ue, ref repl) in &edits[1..] {
                if !span_contains(&tdrop, us, ue) {
                    combined.push((us, ue, repl.clone()));
                }
            }
            let tuse_re = re(&format!(r"\b{}\b", tname));
            for u in finditer(&tuse_re, clean, body_from, part.end) {
                if !span_contains(&tdrop, u[0].unwrap(), u[1].unwrap()) {
                    combined.push((u[0].unwrap(), u[1].unwrap(), cs(&param)));
                }
            }
            out.push((cs(FAMILY), edit(source, &combined)));
        }
        // Combined child: drop home + narrow param + drop redundant `& 0xFF`/`& 0xFFFF` mask on a call
        // argument + narrow the callee's local prototype parameter to match.
        if let Some(combined) = build_callee_proto_narrow_edits(
            clean,
            0,
            sig_at,
            body_from,
            part.end,
            (m[0].unwrap(), m[1].unwrap()),
            (ts, te),
            &home,
            &param,
            &edits[1..],
            primary_mask.0,
            primary_mask.1,
        ) {
            out.push((cs(FAMILY), edit(source, &combined)));
        }
    }
    offset_home_variants(source, clean, name, body_from, part.end, &mut out);
    out
}

#[allow(clippy::too_many_arguments)]
fn build_callee_proto_narrow_edits(
    clean: &[char],
    proto_from: usize,
    proto_end: usize,
    body_from: usize,
    body_end: usize,
    decl_span: (usize, usize),
    param_ty_span: (usize, usize),
    home: &str,
    param: &str,
    deref_edits: &[(usize, usize, Vec<char>)],
    narrow_ty: &str,
    mask: &str,
) -> Option<Vec<(usize, usize, Vec<char>)>> {
    let mask_pat = mask_regex(mask);
    let deref_pat = format!(r"(?:\(\s*\*\s*{h}\s*\)|\*\s*{h}\b|\b{h}\s*\[\s*0\s*\])", h = home);
    let masked_arg_re = re(&format!(r"^\(?\s*{d}\s*&\s*{m}\s*\)?$", d = deref_pat, m = mask_pat));
    let call_re = re(r"\b([A-Za-z_]\w*)\s*\(");

    let mut proto_edits: Vec<(usize, usize, Vec<char>)> = vec![];
    let mut masked_spans: Vec<(usize, usize)> = vec![];

    for cm in finditer(&call_re, clean, body_from, body_end) {
        let callee = text(clean, cm[2].unwrap(), cm[3].unwrap());
        if matches!(callee.as_str(), "if" | "while" | "for" | "switch" | "return" | "sizeof") {
            continue;
        }
        let open_paren = cm[1].unwrap() - 1;
        let Some(close_paren) = matching_paren(clean, open_paren, body_end) else {
            continue;
        };
        let args = split_top_level_commas(clean, open_paren + 1, close_paren);
        for (arg_idx, (as_, ae)) in args.into_iter().enumerate() {
            let trimmed = trim_span(clean, as_, ae);
            if trimmed.0 >= trimmed.1 {
                continue;
            }
            let arg_text = text(clean, trimmed.0, trimmed.1);
            if finditer(&masked_arg_re, &cs(&arg_text), 0, arg_text.len()).is_empty() {
                continue;
            }
            if let Some((pts, pte)) = find_callee_wide_param_span(clean, proto_from, proto_end, &callee, arg_idx) {
                if !proto_edits.iter().any(|&(s, e, _)| s == pts && e == pte) {
                    proto_edits.push((pts, pte, cs(narrow_ty)));
                }
                masked_spans.push(trimmed);
            }
        }
    }

    if proto_edits.is_empty() {
        return None;
    }

    let mut combined: Vec<(usize, usize, Vec<char>)> = vec![
        (decl_span.0, decl_span.1, vec![]),
        (param_ty_span.0, param_ty_span.1, cs(narrow_ty)),
    ];
    combined.extend(proto_edits);
    for &(ms, me) in &masked_spans {
        combined.push((ms, me, cs(param)));
    }
    for &(us, ue, ref repl) in deref_edits {
        if !span_contains(&masked_spans, us, ue) {
            combined.push((us, ue, repl.clone()));
        }
    }
    Some(combined)
}

fn matching_paren(clean: &[char], open: usize, limit: usize) -> Option<usize> {
    if open >= limit || clean[open] != '(' {
        return None;
    }
    let mut depth = 0usize;
    for i in open..limit {
        match clean[i] {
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

fn split_top_level_commas(clean: &[char], from: usize, to: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut depth = 0usize;
    let mut start = from;
    for i in from..to {
        match clean[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                out.push((start, i));
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < to || !out.is_empty() {
        out.push((start, to));
    }
    out
}

fn trim_span(clean: &[char], mut s: usize, mut e: usize) -> (usize, usize) {
    while s < e && clean[s].is_whitespace() {
        s += 1;
    }
    while e > s && clean[e - 1].is_whitespace() {
        e -= 1;
    }
    (s, e)
}

fn find_callee_wide_param_span(
    clean: &[char],
    from: usize,
    to: usize,
    callee: &str,
    arg_idx: usize,
) -> Option<(usize, usize)> {
    let proto_re = re(&format!(r"\b{}\s*\(", callee));
    let wide_param_re = re(r"^(s32|int|u32|unsigned int|M2C_UNK)(?:\s+[A-Za-z_]\w*)?$");
    for pm in finditer(&proto_re, clean, from, to) {
        let open_paren = pm[1].unwrap() - 1;
        let Some(close_paren) = matching_paren(clean, open_paren, to) else {
            continue;
        };
        let mut after = close_paren + 1;
        while after < to && clean[after].is_whitespace() {
            after += 1;
        }
        if after >= to || clean[after] != ';' {
            continue;
        }
        let params = split_top_level_commas(clean, open_paren + 1, close_paren);
        let Some(&(ps, pe)) = params.get(arg_idx) else {
            continue;
        };
        let (ts, te) = trim_span(clean, ps, pe);
        if ts >= te {
            continue;
        }
        let ptext = text(clean, ts, te);
        let pchars = cs(&ptext);
        if let Some(wm) = finditer(&wide_param_re, &pchars, 0, pchars.len()).into_iter().next() {
            let ws = wm[2].unwrap();
            let we = wm[3].unwrap();
            return Some((ts + ws, ts + we));
        }
    }
    None
}

fn find_home_masked_temp(
    clean: &[char],
    body_from: usize,
    body_end: usize,
    home: &str,
    param: &str,
    mask: &str,
) -> Option<(String, Vec<(usize, usize)>)> {
    let mask_pat = mask_regex(mask);
    let deref_pat = format!(r"(?:\(\s*\*\s*{h}\s*\)|\*\s*{h}\b|\b{h}\s*\[\s*0\s*\])", h = home);
    let inline_re = re(&format!(
        r"[ \t]*(?:s32|int|u32|unsigned int|s16|u16|s8|u8)\s+([A-Za-z_]\w*)\s*=\s*\(?\s*{d}\s*&\s*{m}\s*\)?\s*;[ \t]*\n?",
        d = deref_pat,
        m = mask_pat,
    ));
    let mut candidates: Vec<(String, Vec<(usize, usize)>)> = vec![];
    for m in finditer(&inline_re, clean, body_from, body_end) {
        let temp = text(clean, m[2].unwrap(), m[3].unwrap());
        if temp != param && temp != home {
            candidates.push((temp, vec![(m[0].unwrap(), m[1].unwrap())]));
        }
    }
    let assign_re = re(&format!(
        r"[ \t]*([A-Za-z_]\w*)\s*=\s*\(?\s*{d}\s*&\s*{m}\s*\)?\s*;[ \t]*\n?",
        d = deref_pat,
        m = mask_pat,
    ));
    for m in finditer(&assign_re, clean, body_from, body_end) {
        let temp = text(clean, m[2].unwrap(), m[3].unwrap());
        if temp == param || temp == home {
            continue;
        }
        let decl_re = re(&format!(
            r"[ \t]*(?:s32|int|u32|unsigned int|s16|u16|s8|u8)\s+{t}\s*;[ \t]*\n?",
            t = temp,
        ));
        let decls: Vec<_> = finditer(&decl_re, clean, body_from, body_end);
        if decls.len() == 1 {
            candidates.push((
                temp,
                vec![
                    (decls[0][0].unwrap(), decls[0][1].unwrap()),
                    (m[0].unwrap(), m[1].unwrap()),
                ],
            ));
        }
    }
    for (temp, drop_spans) in candidates {
        let mut_re = re(&format!(
            r"\b{t}\s*(?:=[^=]|\+=|-=|\*=|/=|%=|&=|\|=|\^=|<<=|>>=|\+\+|--)|(?:\+\+|--|(?&))\s*{t}\b",
            t = temp,
        ));
        let mut mutated_outside = false;
        for u in finditer(&mut_re, clean, body_from, body_end) {
            if !span_contains(&drop_spans, u[0].unwrap(), u[1].unwrap()) {
                mutated_outside = true;
                break;
            }
        }
        if !mutated_outside {
            return Some((temp, drop_spans));
        }
    }
    None
}

fn narrow_pair_for(ptr_ty: &str, off: &str) -> Option<(&'static str, &'static str, &'static str)> {
    match (ptr_ty, off) {
        ("u8" | "unsigned char", "3") => Some(("u8", "s8", "0xFF")),
        ("s8" | "signed char" | "char", "3") => Some(("s8", "u8", "0xFF")),
        ("u16" | "unsigned short", "1") => Some(("u16", "s16", "0xFFFF")),
        ("s16" | "signed short" | "short", "1") => Some(("s16", "u16", "0xFFFF")),
        _ => None,
    }
}

fn span_contains(spans: &[(usize, usize)], s: usize, e: usize) -> bool {
    spans.iter().any(|&(a, b)| s >= a && e <= b)
}

fn mask_regex(mask: &str) -> &'static str {
    if mask == "0xFFFF" {
        r"0[xX][fF][fF][fF][fF][uU]?"
    } else {
        r"0[xX][fF][fF][uU]?"
    }
}

fn find_masked_temp(
    clean: &[char],
    body_from: usize,
    body_end: usize,
    param: &str,
    mask: &str,
) -> Option<(String, Vec<(usize, usize)>)> {
    let mask_pat = mask_regex(mask);
    let inline_re = re(&format!(
        r"[ \t]*(?:s32|int|u32|unsigned int|s16|u16|s8|u8)\s+([A-Za-z_]\w*)\s*=\s*\(?\s*{p}\s*&\s*{m}\s*\)?\s*;[ \t]*\n?",
        p = param,
        m = mask_pat,
    ));
    let mut candidates: Vec<(String, Vec<(usize, usize)>)> = vec![];
    for m in finditer(&inline_re, clean, body_from, body_end) {
        let temp = text(clean, m[2].unwrap(), m[3].unwrap());
        if temp != param {
            candidates.push((temp, vec![(m[0].unwrap(), m[1].unwrap())]));
        }
    }
    let assign_re = re(&format!(
        r"[ \t]*([A-Za-z_]\w*)\s*=\s*\(?\s*{p}\s*&\s*{m}\s*\)?\s*;[ \t]*\n?",
        p = param,
        m = mask_pat,
    ));
    for m in finditer(&assign_re, clean, body_from, body_end) {
        let temp = text(clean, m[2].unwrap(), m[3].unwrap());
        if temp == param {
            continue;
        }
        let decl_re = re(&format!(
            r"[ \t]*(?:s32|int|u32|unsigned int|s16|u16|s8|u8)\s+{t}\s*;[ \t]*\n?",
            t = temp,
        ));
        let decls: Vec<_> = finditer(&decl_re, clean, body_from, body_end);
        if decls.len() == 1 {
            candidates.push((
                temp,
                vec![
                    (decls[0][0].unwrap(), decls[0][1].unwrap()),
                    (m[0].unwrap(), m[1].unwrap()),
                ],
            ));
        }
    }
    for (temp, drop_spans) in candidates {
        let mut_re = re(&format!(
            r"\b{t}\s*(?:=[^=]|\+=|-=|\*=|/=|%=|&=|\|=|\^=|<<=|>>=|\+\+|--)|(?:\+\+|--|(?&))\s*{t}\b",
            t = temp,
        ));
        let mut mutated_outside = false;
        for u in finditer(&mut_re, clean, body_from, body_end) {
            if !span_contains(&drop_spans, u[0].unwrap(), u[1].unwrap()) {
                mutated_outside = true;
                break;
            }
        }
        if !mutated_outside {
            return Some((temp, drop_spans));
        }
    }
    None
}

fn rhs_matches_param_or_temp(rhs: &str, param: &str, mask: &str, temp: Option<&str>) -> bool {
    let t = rhs.trim();
    if t == param {
        return true;
    }
    if let Some(tn) = temp {
        if t == tn {
            return true;
        }
    }
    let pat = re(&format!(
        r"^(?:\(\s*(?:u8|s8|u16|s16|unsigned char|signed char|char|unsigned short|short)\s*\)\s*{p}|\(?\s*{p}\s*&\s*{m}\s*\)?)$",
        p = param,
        m = mask_regex(mask),
    ));
    !finditer(&pat, &cs(t), 0, t.len()).is_empty()
}

fn offset_home_variants(
    source: &[char],
    clean: &[char],
    name: &[char],
    body_from: usize,
    body_end: usize,
    out: &mut Vec<(Vec<char>, Vec<char>)>,
) {
    let ptr_ty = r"(?:unsigned char|signed char|unsigned short|signed short|u8|s8|char|u16|s16|short)";
    // Case A: inline `u8 *p = (u8 *) &arg0 + 3;`
    let inline_home = re(&format!(
        r"[ \t]*({pt})\s*\*\s*([A-Za-z_]\w*)\s*=\s*\(\s*{pt}\s*\*\s*\)\s*&\s*([A-Za-z_]\w*)\s*\+\s*(3|1)\s*;[ \t]*\n?",
        pt = ptr_ty,
    ));
    // Case B: split `u8 *p;` and `p = (u8 *) &arg0 + 3;`
    let split_decl = re(&format!(r"[ \t]*({pt})\s*\*\s*([A-Za-z_]\w*)\s*;[ \t]*\n?", pt = ptr_ty));

    let mut found: Vec<(String, String, &'static str, &'static str, &'static str, Vec<(usize, usize)>)> = vec![];

    for m in finditer(&inline_home, clean, body_from, body_end) {
        let pty = text(clean, m[2].unwrap(), m[3].unwrap());
        let home = text(clean, m[4].unwrap(), m[5].unwrap());
        let param = text(clean, m[6].unwrap(), m[7].unwrap());
        let off = text(clean, m[8].unwrap(), m[9].unwrap());
        if let Some((primary, alt, mask)) = narrow_pair_for(&pty, &off) {
            found.push((home, param, primary, alt, mask, vec![(m[0].unwrap(), m[1].unwrap())]));
        }
    }

    for dm in finditer(&split_decl, clean, body_from, body_end) {
        let pty = text(clean, dm[2].unwrap(), dm[3].unwrap());
        let home = text(clean, dm[4].unwrap(), dm[5].unwrap());
        let assign_re = re(&format!(
            r"[ \t]*{h}\s*=\s*\(\s*{pt}\s*\*\s*\)\s*&\s*([A-Za-z_]\w*)\s*\+\s*(3|1)\s*;[ \t]*\n?",
            h = home,
            pt = ptr_ty,
        ));
        let assigns: Vec<_> = finditer(&assign_re, clean, body_from, body_end);
        if assigns.len() != 1 {
            continue;
        }
        let am = &assigns[0];
        let param = text(clean, am[2].unwrap(), am[3].unwrap());
        let off = text(clean, am[4].unwrap(), am[5].unwrap());
        if let Some((primary, alt, mask)) = narrow_pair_for(&pty, &off) {
            found.push((
                home,
                param,
                primary,
                alt,
                mask,
                vec![(dm[0].unwrap(), dm[1].unwrap()), (am[0].unwrap(), am[1].unwrap())],
            ));
        }
    }

    let head = text(clean, 0, body_from);
    let sig_at = head.rfind(&format!("{}(", text(name, 0, name.len()))).unwrap_or(0);
    let head_chars = cs(&head);

    for (home, param, primary, alt, mask, init_spans) in found {
        let ptn = re(&format!(r"\b({})\s+{}\b", WIDE.join("|"), param));
        let Some(pm) = finditer(&ptn, &head_chars, sig_at, head_chars.len()).last().cloned() else {
            continue;
        };
        let (ts, te) = (pm[2].unwrap(), pm[3].unwrap());
        let masked_temp = find_masked_temp(clean, body_from, body_end, &param, mask);
        let temp_name = masked_temp.as_ref().map(|(n, _)| n.as_str());

        let store_re = re(&format!(
            r"[ \t]*(?:\(\s*\*\s*{h}\s*\)|\*\s*{h}\b|\b{h}\s*\[\s*0\s*\])\s*=\s*([^;]+);[ \t]*\n?",
            h = home,
        ));
        let mut ignored = init_spans.clone();
        let mut store_spans: Vec<(usize, usize)> = vec![];
        let mut clean_uses = true;
        for sm in finditer(&store_re, clean, body_from, body_end) {
            if span_contains(&init_spans, sm[0].unwrap(), sm[1].unwrap()) {
                continue;
            }
            let rhs = text(clean, sm[2].unwrap(), sm[3].unwrap());
            if !rhs_matches_param_or_temp(&rhs, &param, mask, temp_name) {
                clean_uses = false;
                break;
            }
            let sp = (sm[0].unwrap(), sm[1].unwrap());
            store_spans.push(sp);
            ignored.push(sp);
        }
        if !clean_uses {
            continue;
        }

        let mention = re(&format!(r"(\*\s*{h}\b|\b{h}\s*\[\s*0\s*\])|\b{h}\b", h = home));
        let mut base_edits: Vec<(usize, usize, Vec<char>)> =
            init_spans.iter().chain(store_spans.iter()).map(|&(s, e)| (s, e, vec![])).collect();
        let mut read_count = 0usize;
        for u in finditer(&mention, clean, body_from, body_end) {
            if span_contains(&ignored, u[0].unwrap(), u[1].unwrap()) {
                continue;
            }
            if u[2].is_none() {
                clean_uses = false;
                break;
            }
            read_count += 1;
            base_edits.push((u[0].unwrap(), u[1].unwrap(), cs(&param)));
        }
        if !clean_uses || (read_count == 0 && store_spans.is_empty()) {
            continue;
        }

        // Combined child first: narrow param + drop home + inline redundant masked local.
        if let Some((ref tname, ref tdrop)) = masked_temp {
            let mut combined = base_edits.clone();
            combined.push((ts, te, cs(primary)));
            let mut skip_temp = ignored.clone();
            for &(s, e) in tdrop {
                if !span_contains(&ignored, s, e) {
                    combined.push((s, e, vec![]));
                    skip_temp.push((s, e));
                }
            }
            let tuse_re = re(&format!(r"\b{}\b", tname));
            for u in finditer(&tuse_re, clean, body_from, body_end) {
                if !span_contains(&skip_temp, u[0].unwrap(), u[1].unwrap()) {
                    combined.push((u[0].unwrap(), u[1].unwrap(), cs(&param)));
                }
            }
            out.push((cs(FAMILY), edit(source, &combined)));
        }

        let mut primary_edits = base_edits.clone();
        primary_edits.push((ts, te, cs(primary)));
        out.push((cs(FAMILY), edit(source, &primary_edits)));

        let mut alt_edits = base_edits;
        alt_edits.push((ts, te, cs(alt)));
        out.push((cs(FAMILY), edit(source, &alt_edits)));
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "home_pointer_narrow_param.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(a: &str) -> Vec<char> {
    super::fmt::text(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &[char]) -> String {
        t.iter().collect()
    }

    #[test]
    fn home_is_dropped_and_parameter_narrowed() {
        let src = cs("void f(u8 *arg0, s32 arg1) {\nint *__repair_home1 = &arg1;\n\n    int temp;\n    temp = *__repair_home1 & 0xFF;\n    if (temp) {\n        g(arg0);\n    }\n}\n");
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 6);
        assert!(s(&res[0].1).contains("s32 arg1) {") && !s(&res[0].1).contains("__repair_home1"));
        let first = s(&res[1].1);
        assert!(first.contains("void f(u8 *arg0, u8 arg1)") && first.contains("temp = arg1 & 0xFF;") && !first.contains("__repair_home1"), "{first}");
        let combined = s(&res[5].1);
        assert!(
            combined.contains("void f(u8 *arg0, u8 arg1)")
                && !combined.contains("__repair_home1")
                && !combined.contains("temp")
                && combined.contains("if (arg1)"),
            "{combined}"
        );
    }

    #[test]
    fn repair_home_with_parenthesised_deref_masked_temp_is_inlined() {
        let src = cs(
            "void f(s32 arg0)\n{\n  int *__repair_home0 = &arg0;\n  s32 temp_s5;\n  temp_s5 = (*__repair_home0) & 0xFF;\n  if (temp_s5 != 0) {\n    g(temp_s5);\n  }\n}\n",
        );
        let res = variants(&src, &cs("f"));
        let combined = s(&res.last().unwrap().1);
        assert!(combined.contains("void f(u8 arg0)"), "{combined}");
        assert!(!combined.contains("__repair_home0") && !combined.contains("temp_s5"), "{combined}");
        assert!(combined.contains("if (arg0 != 0)") && combined.contains("g(arg0);"), "{combined}");
    }

    #[test]
    fn parenthesised_deref_is_replaced_whole() {
        let src = cs("void f(s32 arg1) {\nint *__repair_home1 = &arg1;\n    g((*__repair_home1));\n}\n");
        let t: String = variants(&src, &cs("f"))[0].1.iter().collect();
        assert!(t.contains("g(arg1);"), "{t}");
    }

    #[test]
    fn home_used_otherwise_is_kept() {
        let src = cs("void f(s32 arg1) {\nint *__repair_home1 = &arg1;\n    g(__repair_home1);\n}\n");
        assert!(variants(&src, &cs("f")).is_empty());
    }

    #[test]
    fn big_endian_byte_offset_home_with_masked_temp() {
        let src = cs(
            "void f(s32 arg0)\n{\n  s32 temp_a2;\n  u8 *p;\n  p = (u8 *) &arg0 + 3;\n  temp_a2 = arg0 & 0xFF;\n  if (temp_a2 < 0x10)\n  {\n    do { *p = temp_a2; log_fn(temp_a2); } while (0);\n    use_fn(tbl[*p]);\n  }\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 3);
        let combined = s(&res[0].1);
        assert!(combined.contains("void f(u8 arg0)"), "{combined}");
        assert!(!combined.contains("u8 *p") && !combined.contains("temp_a2"), "{combined}");
        assert!(combined.contains("if (arg0 < 0x10)"), "{combined}");
        assert!(combined.contains("log_fn(arg0)"), "{combined}");
        assert!(combined.contains("use_fn(tbl[arg0])"), "{combined}");
    }

    #[test]
    fn inline_halfword_offset_home() {
        let src = cs(
            "void f(s32 arg0) {\n    u16 *p = (u16 *) &arg0 + 1;\n    *p = (u16) arg0;\n    use_fn(*p);\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 2);
        let first = s(&res[0].1);
        assert!(first.contains("void f(u16 arg0)"), "{first}");
        assert!(!first.contains("u16 *p") && first.contains("use_fn(arg0);"), "{first}");
    }

    #[test]
    fn offset_home_with_unrelated_store_is_kept() {
        let src = cs(
            "void f(s32 arg0, s32 other) {\n    u8 *p = (u8 *) &arg0 + 3;\n    *p = other;\n    use_fn(*p);\n}\n",
        );
        assert!(variants(&src, &cs("f")).is_empty());
    }

    #[test]
    fn repair_home_masked_call_arg_narrows_callee_prototype() {
        let src = cs(
            "s32 callee(void *, s32);\n\nvoid f(u8 *arg0, s32 arg1) {\n    int *__repair_home1 = &arg1;\n    callee(arg0, (*__repair_home1) & 0xFF);\n}\n",
        );
        let res = variants(&src, &cs("f"));
        let combined = s(&res.last().unwrap().1);
        assert!(combined.contains("s32 callee(void *, u8);"), "{combined}");
        assert!(combined.contains("void f(u8 *arg0, u8 arg1)"), "{combined}");
        assert!(!combined.contains("__repair_home1"), "{combined}");
        assert!(combined.contains("callee(arg0, arg1);"), "{combined}");
    }
}
