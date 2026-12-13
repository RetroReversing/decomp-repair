//! measured_loop_count_pointer.py: a measured count-pointer access around a linked-list loop latch.
//! `resolve` (the Python callable giving a symbol's measured address) is a closure; `rows` are the `(row[1], row[2])`
//! texts only (the module reads nothing else of a row). Keep-Python domain: `variants` answers `Err` for a literal
//! beyond 128 bits and for a non-ASCII hexadecimal digit in the instruction text (`normalized_integer_lines`).
use super::csource::{blank, find};
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, re, re_m, slice, Edit};
use super::wave3_m_util::{fullmatch, grp, strip};
use super::{cs, escape, rx};

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "measured_loop_count_pointer";

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn int_(t: &[char]) -> R<i128> {
    integer(t).ok_or(())
}

fn join_lines(rows: &[(Text, Text)], side: usize) -> R<Text> {
    let lines: Vec<Text> = rows.iter().map(|r| if side == 1 { r.0.clone() } else { r.1.clone() }).filter(|t| !t.is_empty()).collect();
    let norm = normalized_integer_lines(&lines).ok_or(())?;
    let mut out: Text = vec![];
    for (k, l) in norm.iter().enumerate() {
        if k > 0 {
            out.push('\n');
        }
        out.extend_from_slice(l);
    }
    Ok(out)
}

fn contains_text(hay: &[char], needle: &[char]) -> bool {
    super::wave3_m_util::find_sub(hay, needle, 0).is_some()
}

/// `variants(source, name, header, rows, flags, resolve)`; `resolve = None` is the Python's falsy `resolve`.
pub fn variants(
    source: &[char],
    name: &[char],
    header: &[char],
    rows: &[(Text, Text)],
    flags: &[Text],
    resolve: Option<&dyn Fn(&[char]) -> Option<i128>>,
) -> R<Vec<(String, Text)>> {
    let has = |f: &str| flags.iter().any(|x| st(x) == f);
    let Some(resolve) = resolve else { return Ok(vec![]) };
    if !(has("-mgp32") || has("-mabi=32")) || ["-m64", "-mgp64", "-mabi=64", "-mabi=n32", "-mabi=eabi"].iter().any(|f| has(f)) {
        return Ok(vec![]);
    }
    let (target, candidate) = (join_lines(rows, 1)?, join_lines(rows, 2)?);
    let pattern = re(&format!(
        r"lui \$v0, %hi\(({IDENT})\)\nlw \$v0, %lo\(\1\)\(\$v0\)\naddiu (\$s[0-7]), \2, 1\nlhu \$v1, (\d+)\(\$v0\)\nlw (\$s[0-7]), \(\4\)\nandi \$v0, \2, 255\nsltu \$v0, \$v0, \$v1"
    ));
    // groups: 1 global, 2 index, 3 count, 4 node
    let Some(w) = pattern.search(&target, 0) else { return Ok(vec![]) };
    let (wglobal, windex, wcount, wnode) = (grp(&target, &w, 1).unwrap().to_vec(), grp(&target, &w, 2).unwrap().to_vec(), grp(&target, &w, 3).unwrap().to_vec(), grp(&target, &w, 4).unwrap().to_vec());
    if windex == wnode {
        return Ok(vec![]);
    }
    let (gs, is, ns, cs_) = (st(&wglobal), st(&windex), st(&wnode), st(&wcount));
    let expected = cs(&format!("addiu {is}, {is}, 1\nlw {ns}, ({ns})\nlui $v0, %hi({gs})\nlw $v0, %lo({gs})($v0)\nlhu $v1, {cs_}($v0)"));
    if !contains_text(&candidate, &expected) {
        return Ok(vec![]);
    }
    let Some(original) = view(source, name) else { return Ok(vec![]) };
    let Some(original_end) = close(&original.clean, original.opening, '{', '}') else { return Ok(vec![]) };
    let mut raw_body: Text = slice(source, original.opening + 1, original_end - 1).to_vec();
    let wrapper_re = re(&format!(
        r"/\*__repair_loop_weight\*/__repair_rows:\s*\{{\s*do\s*\{{\s*do\s*\{{\s*({IDENT})\s*\+=\s*1\s*;\s*\}}\s*while\s*\(\s*0\s*\)\s*;\s*\}}\s*while\s*\(\s*0\s*\)\s*;\s*\}}\s*if\s*\(\s*0\s*\)\s*goto\s+__repair_rows\s*;"
    ));
    let wrappers = wrapper_re.find_all(&raw_body);
    let mut source = source.to_vec();
    if !wrappers.is_empty() {
        let n = st(&raw_body).matches("__repair_rows").count();
        if wrappers.len() != 1 || n != 2 {
            return Ok(vec![]);
        }
        let wr = &wrappers[0];
        let mut nb: Text = raw_body[..wr[0].unwrap()].to_vec();
        nb.extend(cs("\n            "));
        nb.extend_from_slice(grp(&raw_body, wr, 1).unwrap());
        nb.extend(cs(" += 1;"));
        nb.extend_from_slice(&raw_body[wr[1].unwrap()..]);
        raw_body = nb;
        let mut ns_: Text = source[..original.opening + 1].to_vec();
        ns_.extend_from_slice(&raw_body);
        ns_.extend_from_slice(&source[original_end - 1..]);
        source = ns_;
    }
    let source = &source[..];
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let end = close(&part.clean, part.opening, '{', '}');
    let span = find(source, name);
    let (Some(end), Some(span)) = (end, span) else { return Ok(vec![]) };
    let proto = cs(&format!(r"\s*void\s+{}\s*\(\s*void\s*\)\s*", e(name)));
    if fullmatch(&[&proto], 0, slice(&part.clean, span.0, part.opening)).is_none() {
        return Ok(vec![]);
    }
    let body = slice(&part.clean, part.opening + 1, end - 1);
    if rx(&[&cs(r"\b(?:volatile|asm|__asm__|setjmp|longjmp|__LINE__|__COUNTER__)\b|(?m:^\s*#)")], 0).search(body, 0).is_some() {
        return Ok(vec![]);
    }
    if re(r"/\*|//").search(slice(source, part.opening + 1, end - 1), 0).is_some() {
        return Ok(vec![]);
    }
    let tail_re = re(&format!(
        r"({IDENT})\s*\+=\s*1\s*;\s*({IDENT})\s*=\s*M2C_FIELD\(\s*\2\s*,\s*void\s*\*\s*\*\s*,\s*0\s*\)\s*;\s*\}}\s*while\s*\(\s*\(u32\)\s*\(\s*\1\s*&\s*({NUMBER})\s*\)\s*<\s*\(u16\)\s*M2C_FIELD\(\s*(M2C_FIELD\(\s*&\s*({IDENT})\s*,\s*void\s*\*\s*\*\s*,\s*({NUMBER})\s*\))\s*,\s*u16\s*\*\s*,\s*({NUMBER})\s*\)\s*\)\s*;"
    ));
    // groups: 1 index, 2 node, 3 mask, 4 base, 5 state, 6 offset, 7 count
    let Some(t) = tail_re.search(body, 0) else { return Ok(vec![]) };
    let tg = |n: usize| grp(body, &t, n).unwrap().to_vec();
    let (t_index, t_node, t_state, t_base, t_count, t_offset) = (tg(1), tg(2), tg(5), tg(4), tg(7), tg(6));
    if int_(&tg(3))? != 255 || int_(&t_count)? != st(&wcount).parse::<i128>().map_err(|_| ())? {
        return Ok(vec![]);
    }
    if re_m(&format!(r"^\s*s32\s+{}\s*;", e(&t_index))).search(body, 0).is_none() {
        return Ok(vec![]);
    }
    if re_m(&format!(r"^\s*void\s*\*\s*{}\s*;", e(&t_node))).search(body, 0).is_none() {
        return Ok(vec![]);
    }
    let (Some(baseaddr), Some(globaladdr)) = (resolve(&t_state), resolve(&wglobal)) else { return Ok(vec![]) };
    if globaladdr != baseaddr + int_(&t_offset)? {
        return Ok(vec![]);
    }
    let base_re = re(&format!(r"M2C_FIELD\(\s*&\s*({IDENT})\s*,\s*void\s*\*\s*\*\s*,\s*({NUMBER})\s*\)"));
    let bases = base_re.find_all(body);
    if bases.len() < 2 {
        return Ok(vec![]);
    }
    for b in &bases {
        if grp(body, b, 1).unwrap() != &t_state[..] || int_(grp(body, b, 2).unwrap())? != int_(&t_offset)? {
            return Ok(vec![]);
        }
    }
    let (amp, mutate) = (re(r"(?&)\s*$"), re(r"\s*(?:=(?!=)|[+*/%&|^-]=|\+\+|--)"));
    for b in &bases {
        if amp.search(&body[..b[0].unwrap()], 0).is_some() || mutate.match_at(&body[b[1].unwrap()..], 0).is_some() {
            return Ok(vec![]);
        }
    }
    let mut hs: Text = header.to_vec();
    hs.push('\n');
    hs.extend_from_slice(source);
    let context = blank(&hs);
    let fresh = cs("__repair_count_ptr");
    let symbol = wglobal.clone();
    if re(&format!(r"\b(?:{}|{})\b", e(&fresh), e(&symbol))).search(&context, 0).is_some() {
        return Ok(vec![]);
    }
    if re(&format!(r"\bextern\s+M2C_UNK\s+{}\s*;", e(&t_state))).search(&context, 0).is_none() {
        return Ok(vec![]);
    }
    if re(&format!(r"\b(?:void|char|s32|u32|int)\s*\*?\s+{}\s*[;=,]", e(&t_state))).search(body, 0).is_some() {
        return Ok(vec![]);
    }
    for (typ, expected_type) in [("s8", r"(?:signed\s+)?char"), ("u16", r"unsigned\s+short(?:\s+int)?"), ("s32", r"(?:signed\s+)?int"), ("u32", r"unsigned\s+int"), ("M2C_UNK", "s32")] {
        let aliases = re(&format!(r"\btypedef\s+([^;{{}}]+?)\s+{typ}\s*;")).find_all(&context);
        if aliases.len() != 1 {
            return Ok(vec![]);
        }
        let al = grp(&context, &aliases[0], 1).unwrap();
        if fullmatch(&[&cs(expected_type)], 0, strip(al)).is_none() {
            return Ok(vec![]);
        }
    }
    let flat = {
        // re.sub(r'\\\r?\n', ' ', context)
        let (mut out, mut i): (Text, usize) = (vec![], 0);
        while i < context.len() {
            if context[i] == '\\' && i + 1 < context.len() && (context[i + 1] == '\n' || (context[i + 1] == '\r' && context.get(i + 2) == Some(&'\n'))) {
                out.push(' ');
                i += if context[i + 1] == '\r' { 3 } else { 2 };
            } else {
                out.push(context[i]);
                i += 1;
            }
        }
        out
    };
    let definitions = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})(\([^\n)]*\))?[ \t]*([^\n]*)")).find_all(&flat);
    let mut protected: Vec<Text> = vec![t_state.clone(), t_index.clone(), t_node.clone(), symbol.clone(), fresh.clone()];
    protected.extend(["s8", "u16", "s32", "u32", "M2C_UNK"].iter().map(|s| cs(s)));
    for m in &definitions {
        if protected.iter().any(|p| p == grp(&flat, m, 1).unwrap()) {
            return Ok(vec![]);
        }
    }
    let mut used: Vec<Text> = re(IDENT).find_all(body).iter().map(|m| body[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    used.extend([t_state.clone(), symbol.clone(), fresh.clone(), cs("u16"), cs("s8")]);
    let defn_ok = cs(r"\s*\(*\s*(?:\(\s*void\s*\*\s*\)\s*)?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*\s*\)*\s*");
    for m in &definitions {
        let dn = grp(&flat, m, 1).unwrap();
        if !used.iter().any(|u| u == dn) {
            continue;
        }
        if dn == &cs("M2C_FIELD")[..] {
            let squeezed: Text = grp(&flat, m, 3).unwrap().iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect();
            if grp(&flat, m, 2) != Some(&cs("(expr, type_ptr, offset)")[..]) || squeezed != cs("(*(type_ptr)((s8*)(expr)+(offset)))") {
                return Ok(vec![]);
            }
        } else if grp(&flat, m, 2).is_some() || fullmatch(&[&defn_ok], 0, grp(&flat, m, 3).unwrap()).is_none() {
            return Ok(vec![]);
        }
    }
    if definitions.iter().filter(|m| grp(&flat, m, 1).unwrap() == &cs("M2C_FIELD")[..]).count() != 1 {
        return Ok(vec![]);
    }
    let mut names: Vec<String> = protected.iter().map(|p| e(p)).collect();
    names.push(e(&cs("M2C_FIELD")));
    if re_m(&format!(r"^\s*#\s*undef\s+({})\b", names.join("|"))).search(&context, 0).is_some() {
        return Ok(vec![]);
    }
    let count = re(&format!(r"M2C_FIELD\(\s*{}\s*,\s*u16\s*\*\s*,\s*{}\s*\)", e(&t_base), e(&t_count)));
    let counts = count.find_all(body);
    if counts.len() != 2 || !(counts[0][0].unwrap() < t[0].unwrap() && t[0].unwrap() < counts[1][0].unwrap()) {
        return Ok(vec![]);
    }
    let insertion = cs(&format!(
        "extern void *{};\nstatic inline u16 *{}(void *p) {{ return (u16 *)((char *)p + {}); }}\n",
        st(&symbol), st(&fresh), st(&t_count)
    ));
    let prefix = (0..span.0).rev().find(|&i| part.clean[i] == '\n').map_or(0, |i| i + 1);
    if !strip(slice(&part.clean, prefix, span.0)).is_empty() {
        return Ok(vec![]);
    }
    let replacement = cs(&format!("(*{}({}))", st(&fresh), st(&symbol)));
    let mut results = vec![];
    for chosen in [&counts[..], &counts[..1]] {
        let mut edits: Vec<Edit> = vec![(prefix, prefix, insertion.clone())];
        let covered: Vec<(usize, usize)> = chosen.iter().map(|c| (c[0].unwrap(), c[1].unwrap())).collect();
        for c in chosen {
            edits.push((part.opening + 1 + c[0].unwrap(), part.opening + 1 + c[1].unwrap(), replacement.clone()));
        }
        for b in &bases {
            let (bs, be) = (b[0].unwrap(), b[1].unwrap());
            if !covered.iter().any(|&(a, z)| a <= bs && be <= z) {
                edits.push((part.opening + 1 + bs, part.opening + 1 + be, symbol.clone()));
            }
        }
        results.push((FAMILY.to_string(), edit(source, &edits)));
    }
    Ok(results)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_loop_count_pointer.variants" => {
            let rows: Vec<(Text, Text)> = items(a[3])
                .into_iter()
                .map(|row| {
                    let it = items(row);
                    (text(it[1]), text(it[2]))
                })
                .collect();
            // The corpus's shape ends `table, present flag`; the app's sends the Python signature's `resolve` alone (`none`, or the table).
            let shaped = a.len() > 6;
            if a.len() < 6 || a[..5].iter().any(|x| *x == "none") || (shaped && a[5] == "none") {
                return Some("ni".into());
            }
            let flags: Vec<Text> = items(a[4]).into_iter().map(text).collect();
            let table: Vec<(Text, i128)> = if a[5] == "none" { vec![] } else { items(a[5]) }
                .into_iter()
                .map(|p| {
                    let it = items(p);
                    (text(it[0]), it[1].parse::<i128>().unwrap())
                })
                .collect();
            let resolver = |sym: &[char]| table.iter().find(|(k, _)| k == sym).map(|(_, v)| *v);
            let present = if shaped { a[6] == "1" } else { a[5] != "none" };
            let resolve: Option<&dyn Fn(&[char]) -> Option<i128>> = if present { Some(&resolver) } else { None };
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, &flags, resolve) {
                Ok(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                Err(()) => "ni".to_string(),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::fmt::wire;
    use super::dispatch;

    /// The app sends the Python signature's `resolve` alone: `none` is `resolve=None`, as the corpus's `[]` table with flag 0 is.
    #[test]
    fn the_apps_shape_without_a_symbol_table_is_answered() {
        let (src, name, header) = (wire("void f(void) {}"), wire("f"), wire(""));
        let app = dispatch("measured_loop_count_pointer.variants", &[&src, &name, &header, "[]", "[]", "none"]).unwrap();
        let corpus = dispatch("measured_loop_count_pointer.variants", &[&src, &name, &header, "[]", "[]", "[]", "0"]).unwrap();
        assert_ne!(app, "ni");
        assert_eq!(app, corpus);
    }
}
