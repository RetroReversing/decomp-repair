//! field_load_hoist_repairs.py: a pointer field read inside an `if`, read before the test as the game did.
use super::csource::{blank, find};
use super::pattern_repairs::{close, close_paren, finditer, group, re, rstrip, slice, span};
use super::wave7_i_util::*;
use super::{cs, escape};

type Text = Vec<char>;

/// `FAMILY`.
pub const FAMILY: &str = "field_load_hoist";

const I: &str = r"[A-Za-z_]\w*";

/// `_written(clean, first, last)`: the field at `clean[first:last]` is a place (assigned, stepped or its address taken).
pub fn written(clean: &[char], first: usize, last: usize) -> bool {
    if re(r"\s*(?:(?:<<|>>|[-+*/%&|^])?=(?!=)|\+\+|--)").match_at(clean, last).is_some() {
        return true;
    }
    let before = rstrip(slice(clean, 0, first));
    let ends = |s: &str| before.ends_with(&cs(s)[..]);
    ends("++") || ends("--") || (ends("&") && !ends("&&"))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let opening = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{');
    let Some(opening) = opening else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}').filter(|&e| e != 0) else { return vec![] };
    if has(&clean, "__repair_hoisted") {
        return vec![];
    }
    // `clean.rfind('(', span0, opening)`; none found: the slice is empty
    let paren = (sp.0..opening).rev().find(|&i| clean[i] == '(');
    let mut params: Vec<Text> = vec![];
    if let Some(p) = paren {
        let region = &clean[p..opening];
        for m in re(&format!(r"({I})\s*(?=[,)])")).find_all(region) {
            let g = group(region, &m, 1).to_vec();
            if !params.contains(&g) {
                params.push(g);
            }
        }
    }
    let assign = re(r"(?<![=!<>])=(?!=)");
    let load_re = re(&format!(r"M2C_FIELD\(\s*({I})\s*,\s*([\w ]+\*\s*\*)\s*,\s*(0x[0-9a-fA-F]+|\d+)\s*\)"));
    let mut result: Vec<(String, Text)> = vec![];
    let scope = &clean[opening..end];
    for cond in re(r"(?m)^([ \t]*)if \(").find_all(scope) {
        let start = opening + span(&cond, 0).0;
        let cond_open = opening + span(&cond, 0).1 - 1;
        let Some(cond_end) = close_paren(&clean, cond_open) else { continue };
        let block = (cond_end..clean.len()).find(|&i| clean[i] == '{');
        let Some(block) = block else { continue };
        if !super::csource::strip(&clean[cond_end..block]).is_empty() {
            continue;
        }
        let block_end = close(&clean, block, '{', '}');
        let mut regions: Vec<(usize, usize)> = vec![(block, block_end.unwrap_or(clean.len()))];
        if assign.search(&clean[cond_open..cond_end.min(clean.len())], 0).is_some() {
            regions.insert(0, (cond_open, cond_end));
        }
        let mut loads: Vec<(usize, Vec<Option<usize>>)> = vec![];
        for &(at, stop) in &regions {
            let region = slice(&clean, at, stop);
            for m in load_re.find_all(region) {
                loads.push((at, m));
            }
        }
        for (at, load) in &loads {
            let at = *at;
            let (l0, l1) = span(load, 0);
            // the match offsets are relative to `clean[at:stop]`
            if at != block && assign.search(slice(&clean, cond_open, at + l0), 0).is_none() {
                continue;
            }
            let reg = &clean[at..];
            let base = group(reg, load, 1);
            if !params.iter().any(|p| &p[..] == base) {
                continue;
            }
            let be = st(base);
            let field = st(group(reg, load, 3));
            if re(&format!(r"(?<![=!<>])\b{be}\s*=(?!=)")).search(&clean[opening..end], 0).is_some() {
                continue;
            }
            if written(&clean, at + l0, at + l1) {
                continue;
            }
            let same = st(&escape(slice(reg, l0, l1)));
            if re(&format!(r"{same}\s*(?:(?:<<|>>|[-+*/%&|^])?=(?!=)|\+\+|--)")).search(slice(&clean, start, at + l0), 0).is_some() {
                continue;
            }
            // Read before the test, the field is what it was at the read only if nothing runs between them, and the test
            // does not guard the pointer it is read through.
            // A store to another field of the same record leaves this one as it was.
            let between = st(slice(&clean, start + 2, at + l0));
            let other = re(&format!(r"(?<![\w.>])M2C_FIELD\(\s*{be}\s*,\s*(?:void\s*\*\s*|[\w ]*?\*+\s*)\*?\s*,\s*(0x[0-9A-Fa-f]+|\d+)\s*\)\s*=(?!=)[^;{{}}]*;"));
            let number = |t: &str| t.strip_prefix("0x").map_or_else(|| t.parse::<i64>().ok(), |h| i64::from_str_radix(h, 16).ok());
            let mine = number(&field);
            let chars = cs(&between);
            let mut left: Vec<char> = chars.clone();
            for m in other.find_all(&chars) {
                let span = m[0].unwrap()..m[1].unwrap();
                let apart = mine.zip(number(&st(&chars[m[2].unwrap()..m[3].unwrap()]))).is_some_and(|(a, b)| (a - b).abs() >= 8);
                let text = st(&chars[span.clone()]);
                if apart && !re(r"\b(?!M2C_FIELD\b)[A-Za-z_]\w*\s*\(").search(&cs(&text), 0).is_some() {
                    left[span].fill(' ');
                }
            }
            // and so does a local of this function's own taking a value
            let own = re(r"(?<=[;{}])\s*([A-Za-z_]\w*)\s*=(?!=)[^;{}()]*(?:M2C_FIELD\([^()]*\))?[^;{}()]*;");
            // declared in this function (a global's `extern` line is not)
            let head = clean[..opening].iter().rposition(|&c| c == '(').unwrap_or(opening);
            let mine_too = slice(&clean, head, end);
            for m in own.find_all(&left.clone()) {
                let name = st(&left[m[2].unwrap()..m[3].unwrap()]);
                let declared = re(&format!(r"\b(?!return\b)[A-Za-z_]\w*[\s*]+{name}\s*[;,)=]"));
                if cs(&name) != base && declared.search(mine_too, 0).is_some() {
                    left[m[0].unwrap()..m[1].unwrap()].fill(' ');
                }
            }
            let between = st(&left).replace("M2C_FIELD", "");
            let bare = re(&format!(r"(?<![\w.>]){be}\b(?!\s*(?:,|->|\[))"));
            // nor into or out of a loop, or past a label something jumps to
            if between.contains(';') || between.contains('}') || re(r"\b(?:do|for|while|goto|switch)\b|[A-Za-z_]\w*\s*:(?!:)").search(&cs(&between), 0).is_some() || bare.search(slice(&clean, cond_open, cond_end), 0).is_some()
                || re(&format!(r"\b(?!if\b|sizeof\b){I}\s*\(")).search(&cs(&between), 0).is_some()
            {
                continue;
            }
            let ty = group(reg, load, 2);
            let pointee = {
                let t = super::csource::strip(ty);
                super::csource::strip(&t[..t.len() - 1]).to_vec()
            };
            let expr = slice(source, at + l0, at + l1);
            let ind = group(&clean[opening..end], &cond, 1);
            let mut text: Text = source[..start.min(source.len())].to_vec();
            text.extend(cs(&format!("{}__repair_hoisted = {};\n", st(ind), st(expr))));
            text.extend_from_slice(slice(source, start, at + l0));
            text.extend(cs("__repair_hoisted"));
            text.extend_from_slice(super::pattern_repairs::slice_from(source, at + l1));
            let mut out: Text = text[..(opening + 1).min(text.len())].to_vec();
            out.extend(cs(&format!("\n    {} __repair_hoisted;\n", st(&pointee))));
            out.extend_from_slice(super::pattern_repairs::slice_from(&text, opening + 1));
            result.push((FAMILY.to_string(), out));
            break;
        }
        if result.len() >= 3 {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "field_load_hoist_repairs.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}

#[cfg(test)]
mod audit14_tests {
    use super::*;

    #[test]
    fn a_read_past_a_call_or_a_null_test_stays_put() {
        let kids = |cond: &str, first: &str| {
            let src = format!("void f(u8 *a) {{\n    if ({cond}) {{\n        {first}M2C_FIELD(M2C_FIELD(a, s32 **, 0x24), s32 *, 0x20) = 0;\n    }}\n}}\n");
            variants(&cs(&src), &cs("f")).len()
        };
        assert_eq!(kids("D != 0", ""), 1);
        assert_eq!(kids("a != NULL", ""), 0);
        assert_eq!(kids("D != 0", "g(a);\n        "), 0);
        assert_eq!(kids("next() != 0", ""), 0);
        // a store to another field of the same record, or to a local, leaves the field as it was
        assert_eq!(kids("D != 0", "M2C_FIELD(a, s32 *, 0x10) = 0;\n        "), 1);
        assert_eq!(kids("D != 0", "M2C_FIELD(a, s32 *, 0x24) = 0;\n        "), 0);
        assert_eq!(kids("D != 0", "M2C_FIELD(a, s32 *, 0x10) = g();\n        "), 0);
        assert_eq!(kids("D != 0", "D_1 = 0;\n        "), 0);
        assert_eq!(kids("D != 0", "x = 0;\n        do {\n        "), 0);
    }
}
