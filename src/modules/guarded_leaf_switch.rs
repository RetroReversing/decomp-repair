//! guarded_leaf_switch.py: m2c's byte globals read back as arrays, and its compare tree of guarded leaves as a `switch`.
//! Complete; `None` (`ni`) where Python raises (`int(x, 0)` on a leading-zero decimal) or a case value passes 128 bits.
use super::csource::{blank, find, splitlines};
use super::integer_repair_support::edit;
use super::pattern_repairs::{finditer, re, re_m, slice_from, Edit};
use super::wave3_m_util::{find_sub, grp, int0, lstrip, strip};
use super::{cs, escape};

type Text = Vec<char>;

pub const REPAIR_META: super::RustRepairMeta = super::RustRepairMeta {
    module: "guarded_leaf_switch",
    families: &["unknown_byte_array", "guarded_leaf_switch"],
    needs: &["source", "name", "asm"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const NAME: &str = r"D_[0-9A-Fa-f]{6,8}";
const NUMBER: &str = r"(?:0x[0-9A-Fa-f]+|\d+)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_pair(text, opening, left, right)`: index of the bracket closing the one at `opening`, if any.
fn pair(text: &[char], opening: usize, left: char, right: char) -> Option<usize> {
    let mut depth = 0i64;
    for index in opening..text.len() {
        if text[index] == left {
            depth += 1;
        } else if text[index] == right {
            depth -= 1;
            if depth == 0 {
                return Some(index);
            }
        }
    }
    None
}

fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let b = b.min(t.len());
    let a = a.min(b);
    &t[a..b]
}

fn byte_arrays(source: &[char], clean: &[char], span: (usize, usize), asm: &[char]) -> Option<Vec<Edit>> {
    let mut edits: Vec<Edit> = vec![];
    let mut taken: Vec<Text> = vec![];
    let body = sl(clean, span.0, span.1);
    let decl = re_m(&format!(r"^[ \t]*extern[ \t]+M2C_UNK[ \t]+({NAME})[ \t]*;"));
    for d in decl.find_all(sl(clean, 0, span.0)) {
        let name = grp(clean, &d, 1).unwrap().to_vec();
        let n = st(&name);
        let fields = re(&format!(r"M2C_FIELD\(\s*&\s*{n}\s*,\s*[su]8\s*\*\s*,\s*({NUMBER})\s*\)")).find_all(body);
        let mut indexed: Vec<(usize, usize, Text)> = vec![];
        for hit in re(&format!(r"\*\s*\(\s*&\s*{n}\s*\+\s*")).find_all(body) {
            let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
            let opening = hs + body[hs..].iter().position(|&c| c == '(').unwrap();
            if let Some(closing) = pair(body, opening, '(', ')') {
                indexed.push((hs, closing + 1, strip(&source[span.0 + he..span.0 + closing]).to_vec()));
            }
        }
        // with no byte member of it, `*(&D + i)` is m2c's word read unless the listing loads bytes of the symbol
        let touches = |ops: &str| re(&format!(r"\b(?:{ops})\s+\$\w+\s*,\s*%lo\(\s*{n}(?:\s*\+\s*(?:0x[0-9A-Fa-f]+|\d+))?\s*\)")).search(asm, 0).is_some();
        if fields.is_empty() && (indexed.is_empty() || !touches("lb|lbu|sb") || touches("lw|lh|lhu|lwl|lwr|lwc1|ldc1|sw|sh|swl|swr|swc1|sdc1")) {
            continue;
        }
        if re(&format!(r"\b{n}\b")).find_all(body).len() != fields.len() + indexed.len() {
            continue;
        }
        taken.push(name.clone());
        edits.push((d[0].unwrap(), d[1].unwrap(), cs(&format!("extern u8 {n}[];"))));
        for h in &fields {
            let mut t = name.clone();
            t.push('[');
            t.extend_from_slice(grp(body, h, 1).unwrap());
            t.push(']');
            edits.push((span.0 + h[0].unwrap(), span.0 + h[1].unwrap(), t));
        }
        let wide_re = re(r"\s*=\s*\(\s*([su]16)\s*\)");
        for (start, end, index) in &indexed {
            let rest = slice_from(body, *end);
            let t = match wide_re.match_at(rest, 0) {
                Some(w) => {
                    let mut t = cs("*(");
                    t.extend_from_slice(grp(rest, &w, 1).unwrap());
                    t.extend(cs(" *) ("));
                    t.extend_from_slice(&name);
                    t.extend(cs(" + "));
                    t.extend_from_slice(index);
                    t.push(')');
                    t
                }
                None => {
                    let mut t = name.clone();
                    t.push('[');
                    t.extend_from_slice(index);
                    t.push(']');
                    t
                }
            };
            edits.push((span.0 + start, span.0 + end, t));
        }
    }
    if taken.is_empty() {
        return None;
    }
    let alt: Vec<String> = taken.iter().map(|t| st(t)).collect();
    for c in re(&format!(r"\(u8\)\s*(?=M2C_FIELD\(\s*&\s*(?:{})\b)", alt.join("|"))).find_all(body) {
        edits.push((span.0 + c[0].unwrap(), span.0 + c[1].unwrap(), vec![]));
    }
    Some(edits)
}

fn guard_constants(clean: &[char], span: (usize, usize)) -> Vec<Edit> {
    let mut edits = vec![];
    let body = sl(clean, span.0, span.1);
    for g in re(&format!(r"\bif\s*\(\s*({NAME})\s*==\s*({NUMBER})\s*\)\s*\{{")).find_all(body) {
        let gend = g[1].unwrap();
        let Some(end) = pair(body, gend - 1, '{', '}') else { continue };
        let name = st(grp(body, &g, 1).unwrap());
        for u in re(&format!(r"(?<=[!=]= ){name}\b(?=\))")).find_all(sl(body, gend, end)) {
            edits.push((span.0 + gend + u[0].unwrap(), span.0 + gend + u[1].unwrap(), grp(body, &g, 2).unwrap().to_vec()));
        }
    }
    edits
}

/// `_block(clean, at)`: `(inside start, inside end, after)` of the `{ ... }` at the next non-space of `at`.
fn block(clean: &[char], at: usize) -> Option<(usize, usize, usize)> {
    let rest = if at <= clean.len() { &clean[at..] } else { &clean[0..0] };
    let opening = at + rest.len() - lstrip(rest).len();
    if opening >= clean.len() || clean[opening] != '{' {
        return None;
    }
    pair(clean, opening, '{', '}').map(|c| (opening + 1, c, c + 1))
}

type Cases = Vec<(u128, Text)>;

fn value_of(t: &[char]) -> Result<u128, ()> {
    int0(t)?.ok_or(())
}

/// `_tree(...)`: `Ok(None)` is Python's `None`, `Err` a Python raise.
fn tree(source: &[char], clean: &[char], start: usize, end: usize, variable: &[char]) -> Result<Option<Cases>, ()> {
    let text = sl(clean, start, end);
    let head = re(&format!(r"\s*if\s*\(\s*{}\s*(!=|>=|<)\s*({NUMBER})\s*\)\s*", esc(variable)));
    let Some(h) = head.match_at(text, 0) else { return Ok(None) };
    let value = value_of(grp(text, &h, 2).unwrap())?;
    let op = st(grp(text, &h, 1).unwrap());
    let rest = start + h[1].unwrap();
    let guarded = re(r"(?:\{\s*return\s*;\s*\}|return\s*;)").match_at(sl(clean, rest, end), 0);
    if op == "!=" {
        if let Some(g) = &guarded {
            return Ok(Some(vec![(value, sl(source, rest + g[1].unwrap(), end).to_vec())]));
        }
    }
    let Some(then) = block(clean, rest) else { return Ok(None) };
    if then.2 > end {
        return Ok(None);
    }
    let Some(other) = re(r"\s*else\s*").match_at(sl(clean, then.2, end), 0) else { return Ok(None) };
    let Some(last) = block(clean, then.2 + other[1].unwrap()) else { return Ok(None) };
    if last.2 > end || !strip(sl(clean, last.2, end)).is_empty() {
        return Ok(None);
    }
    let left = tree(source, clean, then.0, then.1, variable)?;
    let right = tree(source, clean, last.0, last.1, variable)?;
    if op == "!=" {
        let Some(mut left) = left else { return Ok(None) };
        if left.iter().any(|(k, _)| *k == value) {
            return Ok(None);
        }
        left.push((value, sl(source, last.0, last.1).to_vec()));
        return Ok(Some(left));
    }
    let (Some(mut left), Some(right)) = (left, right) else { return Ok(None) };
    if left.iter().any(|(k, _)| right.iter().any(|(r, _)| r == k)) {
        return Ok(None);
    }
    left.extend(right);
    Ok(Some(left))
}

fn switches(source: &[char], clean: &[char], span: (usize, usize)) -> Result<Vec<(String, Text)>, ()> {
    let mut out = vec![];
    let region = sl(clean, span.0, span.1);
    let else_re = re(r"\s*else\s*");
    let brk = re(r"\bbreak\b");
    for head in re(&format!(r"\bif\s*\(\s*({NAME}|\w+)\s*!=\s*{NUMBER}\s*\)\s*\{{")).find_all(region) {
        let start = span.0 + head[0].unwrap();
        let var = grp(region, &head, 1).unwrap().to_vec();
        let Some(then) = block(clean, span.0 + head[1].unwrap() - 1) else { continue };
        let Some(other) = else_re.match_at(sl(clean, then.2, span.1), 0) else { continue };
        let Some(last) = block(clean, then.2 + other[1].unwrap()) else { continue };
        let after: Text = sl(clean, last.2, span.1).iter().copied().filter(|&c| c != '}').collect();
        if !strip(&after).is_empty() {
            continue;
        }
        let Some(cases) = tree(source, clean, start, last.2, &var)? else { continue };
        if cases.is_empty() || cases.len() < 3 || cases.iter().any(|(_, v)| brk.search(&blank(v), 0).is_some()) {
            continue;
        }
        let mut sorted: Vec<u128> = cases.iter().map(|c| c.0).collect();
        sorted.sort();
        let mut appearance: Vec<u128> = cases.iter().map(|c| c.0).collect();
        let pos = |v: &u128| -> isize {
            let t = &cases.iter().find(|c| c.0 == *v).unwrap().1;
            if start > source.len() { -1 } else { find_sub(source, t, start).map_or(-1, |p| p as isize) }
        };
        appearance.sort_by_key(|v| pos(v));
        let mut orders = vec![sorted];
        if appearance != orders[0] {
            orders.push(appearance);
        }
        for order in orders {
            let mut arms = Text::new();
            for value in &order {
                let body = &cases.iter().find(|c| c.0 == *value).unwrap().1;
                let (mut depth, mut kept): (i64, Vec<Text>) = (0, vec![]);
                for line in splitlines(strip(body)) {
                    let line = strip(line);
                    let closes = line.first() == Some(&'}');
                    depth -= closes as i64;
                    let mut k = vec![' '; 4 * depth.max(0) as usize];
                    k.extend_from_slice(line);
                    kept.push(k);
                    depth += line.iter().filter(|&&c| c == '{').count() as i64 - line.iter().filter(|&&c| c == '}').count() as i64 + closes as i64;
                }
                if kept.last().map_or(false, |l| *l == cs("return;")) {
                    kept.pop();
                }
                arms.extend(cs(&format!("case {value}:\n")));
                for l in &kept {
                    arms.extend(cs("    "));
                    arms.extend_from_slice(l);
                    arms.push('\n');
                }
                arms.extend(cs("    break;\n"));
            }
            let mut text = source[..start].to_vec();
            text.extend(cs(&format!("switch ({}) {{\n", st(&var))));
            text.extend(arms);
            text.push('}');
            text.extend_from_slice(&source[last.2..]);
            out.push(("guarded_leaf_switch".to_string(), text));
        }
    }
    Ok(out)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let mut out: Vec<(String, Text)> = vec![];
    let arrays = byte_arrays(source, &clean, span, asm);
    let constants = guard_constants(&clean, span);
    let fam = "unknown_byte_array".to_string();
    if let Some(a) = &arrays {
        if !constants.is_empty() {
            let mut all = a.clone();
            all.extend(constants.iter().cloned());
            out.push((fam.clone(), edit(source, &all)));
        }
        out.push((fam.clone(), edit(source, a)));
    }
    if !constants.is_empty() {
        out.push((fam.clone(), edit(source, &constants)));
    }
    out.extend(switches(source, &clean, span).ok()?);
    let mut uniq: Vec<(String, Text)> = vec![];
    for item in out {
        if !uniq.contains(&item) {
            uniq.push(item);
        }
    }
    Some(uniq.into_iter().filter(|(_, t)| t != source).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_leaf_switch.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &if a.len() > 2 { text(a[2]) } else { vec![] })?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_read_by_offset_is_not_made_a_byte() {
        let made = |line: &str| {
            let src = format!("extern M2C_UNK D_800A0000;\ns32 f(s32 i) {{\n    return {line};\n}}\n");
            variants(&cs(&src), &cs("f"), &[]).unwrap_or_default().iter().any(|c| c.1.iter().collect::<String>().contains("extern u8 D_800A0000[];"))
        };
        assert!(!made("*(&D_800A0000 + (i * 4))"));
        assert!(made("*(&D_800A0000 + i) + M2C_FIELD(&D_800A0000, u8 *, 1)"));
    }
    #[test]
    fn a_byte_load_in_the_listing_says_bytes() {
        let src = cs("extern M2C_UNK D_800A0000;\ns32 f(s32 i) {\n    return *(&D_800A0000 + i);\n}\n");
        let made = |asm: &str| variants(&src, &cs("f"), &cs(asm)).unwrap().len();
        assert_eq!((made("lbu $v0, %lo(D_800A0000)($at)\n") > 0, made("lw $v0, %lo(D_800A0000)($at)\n")), (true, 0));
        assert!(made("sb $zero, %lo(D_800A0000 + 0x2)($at)\n") > 0);
        assert_eq!(made("sb $zero, %lo(D_800A0000)($at)\nsw $zero, %lo(D_800A0000)($at)\n"), 0);
    }
}
