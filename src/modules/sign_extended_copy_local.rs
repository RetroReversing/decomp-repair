//! A wide temporary copied, then sign-extended in place and compared, becomes a narrow local of its own.
//!
//! `t = c + 1; v = t; t = (s16)t; if (lim < t) v = start;` (later uses of `v` all `(s16)v`) becomes
//! `{ s16 n = c + 1; if (lim < n) n = start; v = n; }`, and the same with the comparison's operands mirrored
//! (`n > lim`). Decompilers and earlier repairs write the first shape when the compiler kept the raw sum in one
//! register and its sign-extended copy in another; the wide temporary then shares a pseudo with its other, later
//! lives and lands in the wrong register. An SN GCC 2.7.2 -O1 N64 counter-wrap function (174 instructions) sat at
//! seven register rows (35) with that shape; the narrow local alone left only the limit's load scheduled one slot
//! early (60), and mirroring the comparison then matched (0). `relational_operand_mirror` takes the second step by
//! itself, but nothing reached the first, so both are offered here, the pair as one child. Register explanations are
//! hypotheses read from the judge's rows, not from the compiler's source.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice, span};
use super::{cs, escape, RustRepairMeta};

const FAMILY: &str = "sign_extended_copy_local";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 188,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn st(x: &[char]) -> String {
    x.iter().collect()
}

fn esc(x: &[char]) -> String {
    escape(x).iter().collect()
}

/// `cond` with every whole-word `from` written `to` (never a member after `.` or `->`).
fn rename(cond: &str, from: &str, to: &str) -> String {
    let word = re(&format!(r"(?<![\w.>]){}\b", esc(&cs(from))));
    let chars = cs(cond);
    let edits: Vec<_> = word.find_all(&chars).iter().map(|m| (m[0].unwrap(), m[1].unwrap(), cs(to))).collect();
    st(&edit(&chars, &edits))
}

/// The comparison with its operands swapped, when it is exactly one relational operator at top level.
fn mirror(cond: &str) -> Option<String> {
    let chars: Vec<char> = cond.chars().collect();
    let (mut depth, mut found) = (0i32, None);
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '<' | '>' if depth == 0 => {
                let prev = if i > 0 { chars[i - 1] } else { ' ' };
                let next = chars.get(i + 1).copied().unwrap_or(' ');
                if next == c || prev == '-' || prev == c {
                    i += 2;
                    continue;
                }
                if found.is_some() {
                    return None;
                }
                let width = if next == '=' { 2 } else { 1 };
                found = Some((i, width));
                i += width;
                continue;
            }
            '&' | '|' | '?' | '=' | '!' if depth == 0 => {
                // `a == b`, `a && b` and the like are not one plain relation.
                return None;
            }
            _ => {}
        }
        i += 1;
    }
    let (at, width) = found?;
    let op: String = chars[at..at + width].iter().collect();
    let flipped = match op.as_str() {
        "<" => ">",
        ">" => "<",
        "<=" => ">=",
        ">=" => "<=",
        _ => return None,
    };
    let left: String = chars[..at].iter().collect();
    let right: String = chars[at + width..].iter().collect();
    Some(format!("{} {flipped} {}", right.trim(), left.trim()))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = slice(clean, part.opening, part.end);
    // Dropping the wide temporary's sign-extended value is only safe when nothing loops back to an earlier read.
    if re(r"\b(?:for|while|goto|asm|__asm__|switch)\b").search(body, 0).is_some() {
        return vec![];
    }
    let shape = re(&format!(
        r"(?<=[;{{}}])(?P<lead>\s*)(?P<all>(?P<t>{IDENT})\s*=(?!=)\s*(?P<rhs>[^;{{}}]+?)\s*;\s*(?P<v>{IDENT})\s*=\s*(?P=t)\s*;\s*(?P=t)\s*=\s*\(\s*(?P<ty>s16|s8|short|signed\s+char)\s*\)\s*(?P=t)\s*;\s*if\s*\((?P<cond>[^;{{}}]*)\)\s*(?P<ob>\{{)?\s*(?P=v)\s*=(?!=)\s*(?P<alt>[^;{{}}]+?)\s*;\s*(?P<cb>\}})?)"
    ));
    let g = |k: &str| shape.names[k];
    let mut out: Vec<(String, Vec<char>)> = vec![];
    for hit in finditer(&shape, clean, part.opening, part.end) {
        if hit[2 * g("ob")].is_some() != hit[2 * g("cb")].is_some() {
            continue;
        }
        let t = st(group(clean, &hit, g("t")));
        let v = st(group(clean, &hit, g("v")));
        let ty = st(group(clean, &hit, g("ty")));
        let cond = st(group(clean, &hit, g("cond")));
        let (start, end) = span(&hit, g("all"));
        let word = |w: &str| re(&format!(r"(?<![\w.>]){}\b", esc(&cs(w))));
        if t == v || word(&t).search(&cs(&cond), 0).is_none() || word(&v).search(&cs(&cond), 0).is_some() {
            continue;
        }
        let (rs, re_) = span(&hit, g("rhs"));
        let (as_, ae) = span(&hit, g("alt"));
        let rhs = st(slice(source, rs, re_));
        let alt = st(slice(source, as_, ae));
        if word(&t).search(&cs(&rhs), 0).is_some() || word(&t).search(&cs(&alt), 0).is_some() {
            continue;
        }
        // The temporary's next appearance has to be a fresh assignment, so its narrowed value is never read again.
        let rest = slice(clean, end, part.end);
        if let Some(next) = word(&t).search(rest, 0) {
            let after = st(&rest[next[1].unwrap()..]);
            let after = after.trim_start();
            if !after.starts_with('=') || after.starts_with("==") {
                continue;
            }
        }
        // Every later read of the copy narrows it the same way, so the narrow local keeps the function's meaning.
        let cast = re(&format!(r"\(\s*{}\s*\)\s*$", ty.replace(' ', r"\s+")));
        let mut faithful = true;
        for m in word(&v).find_all(rest) {
            let before = st(&rest[..m[0].unwrap()]);
            let after = st(&rest[m[1].unwrap()..]);
            let after = after.trim_start();
            let assigned = after.starts_with('=') && !after.starts_with("==");
            if !assigned && cast.search(&cs(&before), 0).is_none() {
                faithful = false;
                break;
            }
        }
        if !faithful {
            continue;
        }
        let mut local = format!("{t}_n");
        while word(&local).search(clean, 0).is_some() {
            local.push('_');
        }
        let narrowed = rename(&cond, &t, &local);
        let mut conds = vec![narrowed.clone()];
        if let Some(m) = mirror(&narrowed) {
            conds.insert(0, m);
        }
        for c in conds {
            let text = format!("{{ {ty} {local} = {rhs}; if ({c}) {local} = {alt}; {v} = {local}; }}");
            let child = edit(source, &[(start, end, cs(&text))]);
            if !out.iter().any(|(_, x)| *x == child) {
                out.push((FAMILY.to_string(), child));
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sign_extended_copy_local.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "extern s16 T[];
void f(u8 *p) {
    s32 t;
    s32 v;
    s32 i;
    t = *(u16 *)(p + 0x56) + 1;
    v = t;
    t = (s16)t;
    if (*(u16 *)(p + 0x58) < t)
    {
        v = *(u16 *)(p + 0x54);
    }
    i = ((s16)v) * 8;
    t = T[i] - 3;
    *(s16 *)(p + 2) = t;
}";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn narrows_the_copy_and_mirrors_the_compare() {
        let out = texts(SRC);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains(
            "{ s16 t_n = *(u16 *)(p + 0x56) + 1; if (t_n > *(u16 *)(p + 0x58)) t_n = *(u16 *)(p + 0x54); v = t_n; }"
        ));
        assert!(out[1].contains("if (*(u16 *)(p + 0x58) < t_n) t_n = *(u16 *)(p + 0x54); v = t_n; }"));
        assert!(out.iter().all(|t| t.contains("i = ((s16)v) * 8;") && t.contains("t = T[i] - 3;")));
    }

    #[test]
    fn declines_when_the_narrowed_temporary_or_a_wide_copy_is_read_later() {
        assert!(texts(&SRC.replace("t = T[i] - 3;", "i += t;")).is_empty());
        assert!(texts(&SRC.replace("i = ((s16)v) * 8;", "i = v * 8;")).is_empty());
        assert!(texts(&SRC.replace("    v = t;\n", "    v = t; while (i) i--;\n")).is_empty());
    }

    #[test]
    fn mirror_swaps_one_relation_only() {
        assert_eq!(mirror("a < (b >> 2)").as_deref(), Some("(b >> 2) > a"));
        assert_eq!(mirror("p->x <= y").as_deref(), Some("y >= p->x"));
        assert_eq!(mirror("a < b && c"), None);
        assert_eq!(mirror("a == b"), None);
    }
}
