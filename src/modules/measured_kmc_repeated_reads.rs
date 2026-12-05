//! measured_kmc_repeated_reads.py: repeated global reads visible in KMC target code.
//! `variants(source, name, header, rows, resolve)`: `resolve` is Python's optional callable symbol -> address, here an
//! `Option<&dyn Fn>`. `None` result (`ni`): a hexadecimal operand with a non-ASCII digit in `normalized_integer_lines`, or a number
//! beyond an `i128`.
use super::csource::{blank, find};
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::jutil::named;
use super::large_stack_drafts::shape;
use super::measured_indirect_self_call::Resolve;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, re, slice};
use super::{cs, escape};

type Text = Vec<char>;
type Row = (Text, Text, Text);

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn collapse(t: &[char]) -> Text {
    let words: Vec<&[char]> = t.split(|c| crate::scan::py_isspace(*c)).filter(|w| !w.is_empty()).collect();
    words.join(&' ')
}
fn count_sub(hay: &[char], needle: &[char]) -> usize {
    if needle.is_empty() {
        return hay.len() + 1;
    }
    let (mut n, mut i) = (0, 0);
    while i + needle.len() <= hay.len() {
        if &hay[i..i + needle.len()] == needle {
            n += 1;
            i += needle.len();
        } else {
            i += 1;
        }
    }
    n
}
fn replace_all(hay: &[char], needle: &[char], with: &[char]) -> Text {
    let (mut out, mut i) = (vec![], 0);
    while i < hay.len() {
        if i + needle.len() <= hay.len() && &hay[i..i + needle.len()] == needle {
            out.extend_from_slice(with);
            i += needle.len();
        } else {
            out.push(hay[i]);
            i += 1;
        }
    }
    out
}

/// `variants(source, name, header, rows, resolve=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row], resolve: Resolve) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    if rows.len() != 12 {
        return none;
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target: Text = normalized_integer_lines(&lefts)?.join(&'\n');
    let mut changes: Vec<(Text, Text)> = vec![];
    for r in rows.iter().filter(|r| r.0 != [' ']) {
        let n = normalized_integer_lines(&[r.1.clone(), r.2.clone()])?;
        changes.push((n[0].clone(), n[1].clone()));
    }
    let has_change = |l: &str| changes.iter().any(|(a, b)| a[..] == cs(l)[..] && b.is_empty());
    let Some(mut part) = view(source, name) else { return none };
    let end = match close(&part.clean, part.opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return none,
    };
    part.end = end;
    let body = collapse(part.body());
    let poll_re = re(&format!(
        r"(?:lui \$v1, %hi\((?P<global>{IDENT})\)\nlw \$v1, %lo\((?P=global)\)\(\$v1\)\naddiu \$v0, \$zero, 1\nbne \$v1, \$v0, 40\nnop\naddiu \$v1, \$zero, 1\nlui \$v0, %hi\((?P=global)\)\nlw \$v0, %lo\((?P=global)\)\(\$v0\)\nbeq \$v0, \$v1, 24\nnop\njr \$ra\nnop)\Z"
    ));
    let xor_re = re(&format!(
        r"(?:beqz \$a0, 28\nnop\nlui \$v0, %hi\((?P<global>{IDENT})\)\naddiu \$v0, \$v0, %lo\((?P=global)\)\nlw \$v0, \(\$v0\)\nj (?P<name>{IDENT})\+40\nxor \$v0, \$v0, \$a0\nlui \$v0, %hi\((?P=global)\)\naddiu \$v0, \$v0, %lo\((?P=global)\)\nlw \$v0, \(\$v0\)\njr \$ra\nsltu \$v0, \$zero, \$v0)\Z"
    ));
    let poll = poll_re.match_at(&target, 0);
    let xor = xor_re.match_at(&target, 0);
    let head = slice(&part.clean, 0, part.opening);
    if let Some(p) = &poll {
        let pg = named(&poll_re, &target, p, "global").unwrap().to_vec();
        if has_change(&format!("lui $v0, %hi({})", st(&pg))) {
            let poll_src = shape("if (@global == 1) { do { } while (@global == 1); }", &[]);
            let draft = poll_src.match_at(&body, 0);
            let decl = re(&format!(r"\bextern (?P<type>s32) {}\s*;", st(&pg))).search(head, 0);
            let (Some(d), Some(decl)) = (draft, decl) else { return none };
            let dglobal = named(&poll_src, &body, &d, "global").unwrap().to_vec();
            if dglobal != pg
                || re(&format!(r"\b{}\b", st(&pg))).search(&blank(header), 0).is_some()
                || re(&format!(r"\bvoid {}\(void\)\s*$", st(&escape(name)))).search(head, 0).is_none()
            {
                return none;
            }
            let (ts, te) = (decl[2 * 1 + 0], decl[2 * 1 + 1]);
            // the `type` group is the first group of the declaration pattern
            let (ts, te) = (ts.unwrap(), te.unwrap());
            let fixed = edit(
                source,
                &[(ts, te, cs("volatile s32")), (part.opening + 1, part.end - 1, cs(&format!("\n    while ({} == 1) {{}}\n", st(&dglobal))))],
            );
            return Some(vec![("measured_volatile_global_poll".to_string(), fixed)]);
        }
    }
    if let (Some(x), Some(resolve)) = (&xor, resolve) {
        if named(&xor_re, &target, x, "name").unwrap() != name {
            return none;
        }
        let xg = named(&xor_re, &target, x, "global").unwrap().to_vec();
        let xor_src = shape(
            "s32 @value; if (@arg != 0) { @value = M2C_FIELD(&@base, s32 *, @offset) ^ @arg; } else { @value = M2C_FIELD(&@base, s32 *, @offset); } return @value != 0;",
            &["offset"],
        );
        let draft = xor_src.match_at(&body, 0);
        let sig = re(&format!(r"\bs32 {}\(s32 ({IDENT})\)\s*$", st(&escape(name)))).search(head, 0);
        let (Some(d), Some(sig)) = (draft, sig) else { return none };
        let arg = named(&xor_src, &body, &d, "arg").unwrap().to_vec();
        if head[sig[2].unwrap()..sig[3].unwrap()] != arg[..] || !has_change(&format!("addiu $v0, $v0, %lo({})", st(&xg))) {
            return none;
        }
        let dbase = named(&xor_src, &body, &d, "base").unwrap().to_vec();
        let doff = named(&xor_src, &body, &d, "offset").unwrap().to_vec();
        let Some(base) = resolve(&dbase) else { return none };
        if Some(base.checked_add(integer(&doff)?)?) != resolve(&xg) {
            return none;
        }
        let mut context = part.clean.clone();
        context.extend(blank(header));
        if re(&format!(r"\b{}\b", st(&xg))).search(&context, 0).is_some() {
            return none;
        }
        let expression = cs(&format!("M2C_FIELD(&{}, s32 *, {})", st(&dbase), st(&doff)));
        let body_source = slice(source, part.opening + 1, part.end - 1);
        if count_sub(body_source, &expression) != 2 {
            return none;
        }
        let replacement = replace_all(body_source, &expression, &cs(&format!("*(volatile s32 *)&{}", st(&xg))));
        let at = sig[0].unwrap();
        let fixed = edit(source, &[(at, at, cs(&format!("extern s32 {};\n\n", st(&xg)))), (part.opening + 1, part.end - 1, replacement)]);
        let _ = find;
        return Some(vec![("measured_volatile_global_branch_read".to_string(), fixed)]);
    }
    none
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_repeated_reads.variants" => {
            if a.len() != 5 || a[..4].iter().any(|x| *x == "none") || !a[3].starts_with('[') {
                return Some("ni".into());
            }
            let mut rows: Vec<Row> = vec![];
            for r in items(a[3]) {
                let p = items(r);
                if p.len() != 3 {
                    return Some("ni".into());
                }
                rows.push((text(p[0]), text(p[1]), text(p[2])));
            }
            let table: Option<Vec<(Text, i128)>> = (a[4] != "none").then(|| {
                items(a[4])
                    .iter()
                    .map(|p| {
                        let q = items(p);
                        (text(q[0]), q[1].parse::<i128>().unwrap())
                    })
                    .collect()
            });
            let lookup = |k: &[char]| table.as_ref().and_then(|t| t.iter().find(|(n, _)| n == k).map(|(_, v)| *v));
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, table.as_ref().map(|_| &lookup as &dyn Fn(&[char]) -> Option<i128>));
            Some(r.map_or("ni".to_string(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
