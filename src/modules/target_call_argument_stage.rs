//! target_call_argument_stage.py: stage a nested halfword call result and a late memory argument together (target-guided).
//! Complete; `asm` may be `none` (read as empty), as in Python.
use super::csource::{splitlines, strip};
use super::integer_repair_support::{edit, split_args, view, IDENT};
use super::pattern_repairs::{close_paren, finditer, group, re, re_m, slice, Edit};
use super::wave3_m_util::{fullmatch, sub};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "target_call_argument_stage";
const LIMIT: usize = 24;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn word(name: &[char], hay: &[char]) -> bool {
    re(&format!(r"\b{}\b", esc(name))).search(hay, 0).is_some()
}

fn witness(asm: &[char], outer: &[char]) -> bool {
    let comment = re(r"/\*.*?\*/");
    let spaces = re(r"\s+");
    let lines: Vec<Text> = splitlines(asm)
        .into_iter()
        .map(|row| {
            let cleaned = sub(&comment, &[], row, 0);
            sub(&spaces, &[' '], strip(&cleaned), 0)
        })
        .collect();
    let jal = cs(&format!("(?i:jal) {}", esc(outer)));
    for (i, row) in lines.iter().enumerate() {
        if fullmatch(&[&jal], 0, row).is_none() {
            continue;
        }
        let before = &lines[i.saturating_sub(14)..i];
        let after = &lines[(i + 1).min(lines.len())..(i + 3).min(lines.len())];
        let sll = cs(r"(?i:sll) \$v0,\s*\$v0,\s*(?:0x10|16)");
        let sw = cs(r"(?i:sw) \$\w+,\s*(?:0x18|24)\(\$sp\)");
        let sra = cs(r"(?i:sra) \$a3,\s*\$v0,\s*(?:0x10|16)");
        if before.iter().any(|x| fullmatch(&[&sll], 0, x).is_some())
            && before.iter().any(|x| fullmatch(&[&sw], 0, x).is_some())
            && after.iter().any(|x| fullmatch(&[&sra], 0, x).is_some())
        {
            return true;
        }
    }
    false
}

struct Decl {
    start: usize,
    end: usize,
    name: Text,
}

/// `variants(source, name, asm, header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = slice(clean, part.opening, part.end);
    if re(r"\b(?:volatile|goto|asm|__asm__)\b").search(body, 0).is_some() {
        return vec![];
    }
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    if re_m(r"^\s*#\s*(?:define|undef)\s+(?:s16|s32|note_vol)\b|\btypedef\b[^;]*\bvolatile\b[^;]*\b(?:s16|s32)\s*;").search(&context, 0).is_some() {
        return vec![];
    }
    let declaration = re_m(r"^(?P<indent>[ \t]*)(?P<type>(?!(?:return|goto|else|case|default|break|continue)\b)[A-Za-z_][\w \t]*?[ \t*]+)(?P<name>[A-Za-z_]\w*)[ \t]*;[ \t]*\n");
    let mut declarations: Vec<Decl> = vec![];
    for d in finditer(&declaration, clean, part.opening + 1, part.end) {
        let depth = {
            let t = slice(clean, part.opening + 1, d[0].unwrap());
            t.iter().filter(|&&c| c == '{').count() as i64 - t.iter().filter(|&&c| c == '}').count() as i64
        };
        if depth == 0 && strip(group(clean, &d, 2)) == &cs("s32")[..] {
            declarations.push(Decl { start: d[0].unwrap(), end: d[1].unwrap(), name: group(clean, &d, 3).to_vec() });
        }
    }
    let mut result: Vec<(Text, Text)> = vec![];
    let pan = re_m(&format!(r"^(?P<indent>[ \t]*)(?P<var>{IDENT})\s*=\s*{IDENT}\s*\([^;{{}}]*\)\s*;"));
    let ident_call = re(&format!(r"\s*({IDENT})\s*\("));
    let loops = re(r"\b(?:for|while|do)\b");
    let shape = cs(&format!(r"{IDENT}\s*\(\s*{IDENT}\s*,\s*{IDENT}\s*\)"));
    for m in finditer(&pan, clean, part.opening + 1, part.end) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let indent = group(clean, &m, 1).to_vec();
        let var = group(clean, &m, 2).to_vec();
        if loops.search(slice(clean, part.opening, ms), 0).is_some() {
            continue;
        }
        let rest = slice(clean, me, part.end);
        let Some(call) = ident_call.match_at(rest, 0) else { continue };
        let callee = group(rest, &call, 1).to_vec();
        if !witness(asm, &callee) {
            continue;
        }
        let call_start = me + call[2].unwrap();
        let open = me + call[1].unwrap() - 1;
        let Some(stop) = close_paren(clean, open).filter(|&s| s != 0) else { continue };
        let Some(semi) = re(r"\s*;").match_at(slice(clean, stop, clean.len()), 0) else { continue };
        let semi_end = semi[1].unwrap();
        let spans = split_args(slice(clean, open + 1, stop - 1));
        if spans.len() != 7 {
            continue;
        }
        let args: Vec<Text> = spans.iter().map(|&(a, b)| strip(slice(source, open + 1 + a, open + 1 + b)).to_vec()).collect();
        if fullmatch(&[&shape], 0, &args[3]).is_none() {
            continue;
        }
        if !word(&var, &args[4]) || !args[6].starts_with(&cs("M2C_FIELD(")) {
            continue;
        }
        if re(r"\+\+|--|(?<![=!<>])=(?!=)").search(&args[6], 0).is_some() {
            continue;
        }
        let Some(pan_decl) = declarations.iter().find(|d| d.name == var) else { continue };
        if word(&cs("note_vol"), slice(clean, part.opening, part.end)) {
            continue;
        }
        for carrier in &declarations {
            let v = &carrier.name;
            if args.iter().any(|a| word(v, a)) {
                continue;
            }
            let assigned = re(&format!(r"\b{}\s*=(?!=)", esc(v))).search(slice(clean, part.opening, ms), 0).is_some();
            if *v == var || !assigned {
                continue;
            }
            if word(v, slice(clean, stop + semi_end, part.end)) {
                continue;
            }
            if re(&format!(r"(?&)\s*{}\b", esc(v))).search(slice(clean, part.opening, part.end), 0).is_some() {
                continue;
            }
            let mut updated = args.clone();
            updated[3] = cs("note_vol");
            updated[6] = v.clone();
            let mut line: Text = cs("note_vol = ");
            line.extend_from_slice(&args[3]);
            line.extend(cs("; "));
            line.extend_from_slice(v);
            line.extend(cs(" = "));
            line.extend_from_slice(&args[6]);
            line.extend(cs(";\n"));
            line.extend_from_slice(&indent);
            line.extend_from_slice(&callee);
            line.push('(');
            for (k, u) in updated.iter().enumerate() {
                if k > 0 {
                    line.extend(cs(", "));
                }
                line.extend_from_slice(u);
            }
            line.extend(cs(");"));
            let edits: Vec<Edit> = vec![(pan_decl.end, pan_decl.end, cs("    s16 note_vol;\n")), (call_start, stop + semi_end, line)];
            result.push((cs(FAMILY), edit(source, &edits)));
            if result.len() >= LIMIT {
                return result;
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "target_call_argument_stage.variants" => {
            let asm = if a[2] == "none" { vec![] } else { text(a[2]) };
            let header = a.get(3).map_or(vec![], |h| text(h));
            Some(list(&variants(&text(a[0]), &text(a[1]), &asm, &header), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
