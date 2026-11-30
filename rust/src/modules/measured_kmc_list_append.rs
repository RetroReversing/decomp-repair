//! measured_kmc_list_append.py: recover a target-proven list append from a draft with an uninitialized index. Complete.
//! `rows` are `(_, left, _)` triples; only `left` is read. `None` from `variants`: Python raises or the number is out of
//! range (keep the Python).
use super::compiler_phase_repairs::fresh;
use super::csource::find;
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{py_int, re_m, slice};
use super::wave3_m_util::{fullmatch, grp};
use super::{cs, rx};
use std::collections::BTreeSet;

type Text = Vec<char>;

const TARGET: &str = r"lw \$a3, (?P<table>\d+)\(\$a0\)\naddiu \$v0, \$zero, (?P<mode>\d+)\nbne \$a1, \$v0, [^\n]+\nnop\nlw \$v0, (?P<count>\d+)\(\$a0\)\naddiu \$v1, \$v0, 1\nsll \$v0, \$v0, 2\naddu \$v0, \$v0, \$a3\nsw \$v1, (?P=count)\(\$a0\)\nsw \$a2, (?:0)?\(\$v0\)\njr \$ra\nmove \$v0, \$zero";

fn field() -> String {
    format!(r"M2C_FIELD\(\s*(?P<obj>{IDENT})\s*,\s*s32\s*\*\s*,\s*(?P<count>{NUMBER})\s*\)")
}

fn body_pattern() -> String {
    let field = field();
    format!(
        r"\s*s32\s+(?P<idx>{IDENT})\s*;\s*if\s*\(\s*(?P<mode>{IDENT})\s*==\s*(?P<literal>{NUMBER})\s*\)\s*{{\s*(?P<counter>{field})\s*=\s*\(\s*s32\s*\)\s*\(\s*(?P=idx)\s*\+\s*1\s*\)\s*;\s*(?P<reload>(?P=idx)\s*=\s*(?P=counter)\s*;)\s*\*\s*\(\s*s32\s*\*\s*\)\s*\(\s*\(\s*(?P=idx)\s*\*\s*4\s*\)\s*\+\s*(?P<base>M2C_FIELD\(\s*(?P=obj)\s*,\s*s32\s*\*\s*,\s*(?P<table>{NUMBER})\s*\))\s*\)\s*=\s*(?P<value>{IDENT})\s*;\s*}}\s*return\s+0\s*;\s*"
    )
}

fn nested_group_fix(pattern: &str) -> String {
    // `counter` embeds FIELD, which has its own named groups `obj` and `count`: Python would reject the repeated names, so
    // the original must not do that. It does not: FIELD's groups are only inside `counter` once, and `base` spells its own.
    pattern.to_string()
}

/// `variants(source, name, header, rows)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Vec<char>]) -> Option<Vec<(String, Text)>> {
    let lines: Vec<Text> = rows.to_vec().into_iter().filter(|l| !l.is_empty()).collect();
    let lines = normalized_integer_lines(&lines)?;
    let joined: Text = lines.join(&'\n');
    let target_re = rx(&[&cs(TARGET)], 0);
    let Some(target) = fullmatch(&[&cs(TARGET)], 0, &joined) else { return Some(vec![]) };
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let definition = find(source, name).unwrap().0;
    let sig_re = format!(
        r"\s*s32\s+{}\s*\(\s*void\s*\*\s*({IDENT})\s*,\s*s32\s+({IDENT})\s*,\s*s32\s+({IDENT})\s*\)\s*",
        super::escape(name).iter().collect::<String>()
    );
    let Some(signature) = fullmatch(&[&cs(&sig_re)], 0, slice(&part.clean, definition, part.opening)) else { return Some(vec![]) };
    let sig_text = slice(&part.clean, definition, part.opening);
    let bp = body_pattern();
    let body_rx = rx(&[&cs(&nested_group_fix(&bp))], 0);
    let body_text = part.body();
    let Some(body) = fullmatch(&[&cs(&bp)], 0, body_text) else { return Some(vec![]) };
    let n = &body_rx.names;
    let bg = |k: &str| grp(body_text, &body, n[k]).unwrap();
    let tn = &target_re.names;
    let tg = |k: &str| grp(&joined, &target, tn[k]).unwrap();
    let (obj, mode, value) = (bg("obj"), bg("mode"), bg("value"));
    if grp(sig_text, &signature, 1).unwrap() != obj || grp(sig_text, &signature, 2).unwrap() != mode || grp(sig_text, &signature, 3).unwrap() != value {
        return Some(vec![]);
    }
    let idx = bg("idx");
    let uniq: BTreeSet<&[char]> = [idx, obj, mode, value].into_iter().collect();
    if uniq.len() != 4 {
        return Some(vec![]);
    }
    let btable = integer(bg("table"))?;
    let bcount = integer(bg("count"))?;
    let ttable = py_int(tg("table"), 10)?;
    let tcount = py_int(tg("count"), 10)?;
    if btable != ttable || bcount != tcount {
        return Some(vec![]);
    }
    if integer(bg("literal"))? != py_int(tg("mode"), 10)? || (btable - bcount).abs() < 4 {
        return Some(vec![]);
    }
    let mut context: Text = header.to_vec();
    context.push('\n');
    context.extend_from_slice(source);
    let defs = re_m(r"^\s*#\s*define\s+M2C_FIELD([^\n]*)").find_all(&context);
    if defs.len() != 1 {
        return Some(vec![]);
    }
    let squeezed: String = slice(&context, defs[0][2].unwrap(), defs[0][3].unwrap()).iter().filter(|&&c| !crate::scan::py_isspace(c)).collect();
    if squeezed != "(expr,type_ptr,offset)(*(type_ptr)((s8*)(expr)+(offset)))" || re_m(r"^\s*#\s*undef\s+M2C_FIELD\b").search(&context, 0).is_some() {
        return Some(vec![]);
    }
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})")).find_all(&context).iter().map(|m| context[m[2].unwrap()..m[3].unwrap()].to_vec()).collect();
    if [idx, obj, mode, value].iter().any(|k| macros.contains(*k)) {
        return Some(vec![]);
    }
    let table = fresh(source, header, "repair_list");
    let offset = part.opening + 1;
    let st = |k: &str| body[2 * n[k]].unwrap();
    let en = |k: &str| body[2 * n[k] + 1].unwrap();
    let mut insert_idx: Text = idx.to_vec();
    insert_idx.extend(cs(" = "));
    insert_idx.extend_from_slice(bg("counter"));
    insert_idx.extend(cs(";\n        "));
    let mut decl = cs("\n    s32 ");
    decl.extend(cs(&table));
    decl.extend(cs(" = "));
    decl.extend_from_slice(bg("base"));
    decl.push(';');
    let edits = vec![
        (offset + st("reload"), offset + en("reload"), vec![]),
        (offset + st("counter"), offset + st("counter"), insert_idx),
        (offset + st("base"), offset + en("base"), cs(&table)),
        (offset + body[0].unwrap(), offset + body[0].unwrap(), decl),
    ];
    Some(vec![("recover_list_append_index".to_string(), edit(source, &edits))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_list_append.variants" => {
            let rows: Vec<Text> = items(a[3]).iter().map(|r| text(items(r)[1])).collect();
            match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                None => Some("ni".to_string()),
                Some(r) => Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
            }
        }
        _ => None,
    }
}
