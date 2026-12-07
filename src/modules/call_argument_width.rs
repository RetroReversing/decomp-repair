//! call_argument_width.py: a local (or a callee's parameter) narrowed to the width the target masks that call argument to.
//! Complete for every argument (`asm` `none` reads as empty).
use super::csource::splitlines;
use super::integer_repair_support::{calls, edit, locals_for, split_args, view, View, IDENT};
use super::pattern_repairs::{finditer, group, py_int, re, re_m, span};
use super::repair_preflight::proto_re;
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, rx};
use crate::pyre::IGNORECASE;

type Text = Vec<char>;
const LOCAL: &str = "call_argument_width_local";
const PROTOTYPE: &str = "call_argument_width_prototype";
const CAST: &str = "call_argument_width_cast";
const LIMIT: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], 0, t)
}

/// `witnessed(asm)`: `[(callee, [(argument position, type)])]` for the register arguments the target narrows at a call.
pub fn witnessed(asm: &[char]) -> Vec<(Text, Vec<(usize, &'static str)>)> {
    let comment = re(r"/\*.*?\*/");
    let lines: Vec<Text> = splitlines(asm)
        .into_iter()
        .map(|l| strip(&super::csource::sub(&comment, l, &[])).to_vec())
        .filter(|l| !l.is_empty())
        .collect();
    let call = re(&format!(r"^jal\s+({IDENT})\b"));
    let branch = re(r"^(?:j|jr|jal|jalr|b[a-z0-9]*)\s");
    let label = re(r":$|^(?:glabel|endlabel)\b");
    let mask = rx(&[&cs(r"^andi\s+\$a([0-3])\s*,\s*\$\w+\s*,\s*(0x0*ff|0x0*ffff|255|65535)$")], IGNORECASE);
    let signed = rx(&[&cs(r"^sra\s+\$a([0-3])\s*,\s*\$\w+\s*,\s*(16|24|0x10|0x18)$")], IGNORECASE);
    // IDO masks a narrow argument into a temporary and copies it into the argument register
    // (`andi $t6, $a1, 0xff; or $a1, $t6, $zero`): the copy names the argument the mask belongs to.
    let temp_mask = rx(&[&cs(r"^andi\s+\$(\w+)\s*,\s*\$\w+\s*,\s*(0x0*ff|0x0*ffff|255|65535)$")], IGNORECASE);
    let copy = rx(&[&cs(r"^(?:or|addu|move)\s+\$a([0-3])\s*,\s*\$(\w+)(?:\s*,\s*\$zero)?$")], IGNORECASE);
    let mut found: Vec<(Text, Vec<(usize, &'static str)>)> = vec![];
    for at in 0..lines.len() {
        let Some(c) = call.match_at(&lines[at], 0) else { continue };
        let callee = group(&lines[at], &c, 1).to_vec();
        let mut low = at;
        while low > 0
            && label.search(&lines[low - 1], 0).is_none()
            && branch.match_at(&lines[low - 1], 0).is_none()
            && !(low > 1 && branch.match_at(&lines[low - 2], 0).is_some())
        {
            low -= 1;
        }
        let mut rows: Vec<&Text> = lines[low..at].iter().collect();
        rows.extend(lines[at + 1..(at + 2).min(lines.len())].iter());
        let mut masked: Vec<(Text, &'static str)> = vec![];
        for row in rows {
            let (pos, kind) = if let Some(m) = mask.match_at(row, 0) {
                let v = py_int(group(row, &m, 2), if group(row, &m, 2).len() > 1 && (group(row, &m, 2)[1] == 'x' || group(row, &m, 2)[1] == 'X') { 16 } else { 10 }).unwrap();
                (group(row, &m, 1)[0] as usize - '0' as usize, if v == 0xFF { "u8" } else { "u16" })
            } else if let Some(m) = signed.match_at(row, 0) {
                let g = group(row, &m, 2);
                let v = py_int(g, if g.len() > 1 && (g[1] == 'x' || g[1] == 'X') { 16 } else { 10 }).unwrap();
                (group(row, &m, 1)[0] as usize - '0' as usize, if v == 16 { "s16" } else { "s8" })
            } else if let Some(m) = temp_mask.match_at(row, 0) {
                let g = group(row, &m, 2);
                let v = py_int(g, if g.len() > 1 && (g[1] == 'x' || g[1] == 'X') { 16 } else { 10 }).unwrap();
                masked.retain(|t| t.0 != group(row, &m, 1));
                masked.push((group(row, &m, 1).to_vec(), if v == 0xFF { "u8" } else { "u16" }));
                continue;
            } else if let Some(m) = copy.match_at(row, 0) {
                match masked.iter().find(|t| t.0 == group(row, &m, 2)) {
                    Some(t) => (group(row, &m, 1)[0] as usize - '0' as usize, t.1),
                    None => continue,
                }
            } else {
                continue;
            };
            let at_callee = match found.iter().position(|f| f.0 == callee) {
                Some(i) => i,
                None => {
                    found.push((callee.clone(), vec![]));
                    found.len() - 1
                }
            };
            let ps = &mut found[at_callee].1;
            match ps.iter().position(|p| p.0 == pos) {
                Some(i) => ps[i].1 = kind,
                None => ps.push((pos, kind)),
            }
        }
    }
    found
}

/// `variants(source, name, asm='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let evidence = witnessed(asm);
    if evidence.is_empty() || re_m(r"^\s*#").search(&part.clean, 0).is_some() {
        return vec![];
    }
    let words = ["s32", "u32", "int", "signed int", "unsigned int"];
    let declared: Vec<_> = locals_for(&part)
        .into_iter()
        .filter(|d| {
            let t = st(d.type_(&part));
            let norm = t.split_whitespace().collect::<Vec<_>>().join(" ");
            words.contains(&norm.as_str())
        })
        .collect();
    let mut retypes: Vec<(Text, &str)> = vec![];
    let mut prototypes: Vec<(usize, usize, Text)> = vec![];
    let mut casts: Vec<(usize, usize, Text)> = vec![];
    let mut filled: Vec<(usize, usize, Text)> = vec![];
    let simple = format!(r"(?:\(\s*[\w ]+\)\s*)*-?\w+");
    let bare_p = format!(r"\s*(?:\(\s*[\w ]+\)\s*)*({IDENT})\s*");
    for (callee, positions) in &evidence {
        for (start, end) in calls(&part, callee) {
            let args = split_args(&part.clean[start..end]);
            for &(position, kind) in positions {
                if position >= args.len() {
                    continue;
                }
                let (low, high) = args[position];
                let seg = &part.clean[start + low..start + high];
                if let Some(b) = full(&bare_p, seg) {
                    let n = group(seg, &b, 1);
                    if declared.iter().any(|d| d.name(&part) == n) && !retypes.iter().any(|r| r.0 == n) {
                        retypes.push((n.to_vec(), kind));
                    }
                }
                let expression = strip(seg);
                if !expression.is_empty()
                    && full(&simple, expression).is_none()
                    && re(&format!(r"\(\s*{kind}\s*\)")).match_at(expression, 0).is_none()
                {
                    let lead = seg.len() - super::wave3_m_util::lstrip(seg).len();
                    let at = start + low + lead;
                    let mut t = cs(&format!("({kind}) ("));
                    t.extend_from_slice(&source[at..at + expression.len()]);
                    t.push(')');
                    casts.push((at, at + expression.len(), t));
                }
            }
        }
        let before = &part.clean[..part.opening];
        let protos: Vec<_> = finditer(&proto_re(), before, 0, before.len()).into_iter().filter(|p| group(before, p, 1) == &callee[..]).collect();
        if protos.len() != 1 {
            continue;
        }
        let p = &protos[0];
        let ptext = group(before, p, 2);
        let params = split_args(ptext);
        let (p2s, _) = span(p, 2);
        if params.is_empty() {
            if let Some(list) = filled_prototype(&part, callee, positions) {
                filled.push((p2s, p2s + ptext.len(), cs(&list)));
            }
            continue;
        }
        for &(position, kind) in positions {
            if position >= params.len() {
                continue;
            }
            let (low, high) = params[position];
            let seg = &ptext[low..high];
            if let Some(t) = re(r"\s*(unsigned\s+int|signed\s+int|[su]32|int)\b(?!\s*\*)").match_at(seg, 0) {
                let offset = p2s + low;
                let (ts, te) = span(&t, 1);
                prototypes.push((offset + ts, offset + te, cs(kind)));
            }
        }
    }
    let changes: Vec<(usize, usize, Text)> = retypes
        .iter()
        .map(|(n, kind)| {
            let d = declared.iter().find(|d| d.name(&part) == &n[..]).unwrap();
            (d.type_span.0, d.type_span.1, cs(kind))
        })
        .collect();
    let mut children: Vec<(String, Text)> = vec![];
    if !changes.is_empty() {
        children.push((LOCAL.into(), edit(source, &changes)));
    }
    if !prototypes.is_empty() {
        children.push((PROTOTYPE.into(), edit(source, &prototypes)));
    }
    if changes.len() > 1 {
        for c in changes.iter().take(LIMIT) {
            children.push((LOCAL.into(), edit(source, &[c.clone()])));
        }
    }
    children.truncate(LIMIT + 2);
    if !filled.is_empty() {
        // An unprototyped callee (`f()`) passes the argument at its declared width; the prototype the callee's own
        // definition has narrows it at the call. The local narrowed to the same width pays off only with it.
        children.push((PROTOTYPE.into(), edit(source, &filled)));
        if !changes.is_empty() {
            let mut both = filled.clone();
            both.extend(changes.iter().cloned());
            children.push((PROTOTYPE.into(), edit(source, &both)));
        }
    }
    if !casts.is_empty() {
        children.push((CAST.into(), edit(source, &casts)));
    }
    if casts.len() > 1 {
        for c in casts.iter().take(LIMIT) {
            children.push((CAST.into(), edit(source, &[c.clone()])));
        }
    }
    children
}

/// `filled_prototype(part, callee, positions)`: the parameter list for a callee declared `f()`, from its one call in the
/// function: each argument a plain name of a parameter or local takes that name's type, the narrowed ones `kind`.
/// `None` when the callee is called more than once or an argument's type is not known.
fn filled_prototype(part: &View, callee: &[char], positions: &[(usize, &'static str)]) -> Option<String> {
    let sites = calls(part, callee);
    if sites.len() != 1 {
        return None;
    }
    let (start, end) = sites[0];
    let args = split_args(&part.clean[start..end]);
    if args.is_empty() {
        return None;
    }
    let bare = format!(r"\s*(?:\(\s*[\w ]+\)\s*)*({IDENT})\s*");
    let mut types: Vec<String> = vec![];
    for (index, &(low, high)) in args.iter().enumerate() {
        if let Some(&(_, kind)) = positions.iter().find(|p| p.0 == index) {
            types.push(kind.to_string());
            continue;
        }
        let seg = &part.clean[start + low..start + high];
        let b = full(&bare, seg)?;
        types.push(declared_type(part, group(seg, &b, 1))?);
    }
    Some(types.join(", "))
}

/// `declared_type(part, name)`: the type of the function's parameter or plain local `name`.
fn declared_type(part: &View, name: &[char]) -> Option<String> {
    let head = &part.clean[..part.opening];
    let open = head.iter().rposition(|&c| c == '(')?;
    let close = head.iter().rposition(|&c| c == ')')?;
    let param = re(&format!(r"^\s*((?:const\s+|unsigned\s+|signed\s+)*{IDENT}(?:\s*\*)*)\s*({IDENT})\s*$"));
    if open < close {
        let list = &head[open + 1..close];
        for (low, high) in split_args(list) {
            let seg = &list[low..high];
            if let Some(m) = param.match_at(seg, 0) {
                if group(seg, &m, 2) == name {
                    return Some(st(group(seg, &m, 1)).split_whitespace().collect::<Vec<_>>().join(" "));
                }
            }
        }
    }
    locals_for(part).into_iter().find(|d| d.name(part) == name).map(|d| st(d.type_(part)).split_whitespace().collect::<Vec<_>>().join(" "))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_argument_width.variants" => {
            let asm = if a[2] == "none" { vec![] } else { text(a[2]) };
            Some(list(&variants(&text(a[0]), &text(a[1]), &asm), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod moved_mask_tests {
    use super::*;

    fn t(s: &str) -> Text {
        s.chars().collect()
    }

    #[test]
    fn a_mask_copied_into_an_argument_register_fills_an_empty_prototype() {
        let source = t("s32 g();\nvoid f(u8 *a, u8 b) {\n    s32 temp;\n    temp = b;\n    g(a, temp);\n}\n");
        let asm = t("sw $a1, 0x1c($sp)\nandi $t6, $a1, 0xff\nor $a1, $t6, $zero\njal g\nsw $a0, 0x18($sp)\n");
        let children: Vec<String> = variants(&source, &t("f"), &asm).into_iter().filter(|c| c.0 == PROTOTYPE).map(|c| st(&c.1)).collect();
        assert!(children.iter().any(|c| c.starts_with("s32 g(u8 *, u8);") && c.contains("s32 temp;")), "{children:?}");
        assert!(children.iter().any(|c| c.starts_with("s32 g(u8 *, u8);") && c.contains("u8 temp;")), "{children:?}");
    }

    #[test]
    fn an_argument_of_unknown_type_leaves_the_empty_prototype() {
        let source = t("s32 g();\nvoid f(u8 b) {\n    g(h(), b);\n}\n");
        let asm = t("andi $t6, $a0, 0xff\nor $a1, $t6, $zero\njal g\nnop\n");
        assert!(variants(&source, &t("f"), &asm).iter().all(|c| !st(&c.1).starts_with("s32 g(")  || st(&c.1).starts_with("s32 g();")));
    }
}
