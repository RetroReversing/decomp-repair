//! measured_kmc_global_stores.py: recover two stores through a repeatedly loaded relocated pointer.
//! Public: [`variants`]`(source, name, header, rows, resolve)`; `rows` are `(tag, left, right)`; `resolve` is Python's callable
//! symbol -> address (`None`: not given; an empty table is read as not given, as Python reads an empty dict). `None` (`ni`)
//! only where the Python raises (`integer` of a number it rejects, `normalized_integer_lines` on a non-ASCII hex digit).
use super::csource::blank;
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::large_stack_drafts::shape;
use super::measured_kmc_message_thread::collapse;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, finditer, group, re, re_m, slice};
use super::wave31a_util::{count_sub, replace_sub};
use super::{cs, escape};

type Text = Vec<char>;
type Row = (Text, Text, Text);
type Resolve<'a> = Option<&'a dyn Fn(&[char]) -> Option<i128>>;

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

const SOURCE: &str = "
    M2C_FIELD(M2C_FIELD(&@owner, void **, @pointer), s32 *, 4) = (s32) M2C_FIELD(&@data, s32 *, @first);
    M2C_FIELD(M2C_FIELD(&@owner, void **, @pointer), s32 *, 0) = (s32) M2C_FIELD(&@data, s32 *, @second);
    return 1;
";

fn target_re() -> crate::pyre::Regex {
    re(&format!(
        r"lui \$v1, %hi\((?P<ptr>{IDENT})\)\nlw \$v1, %lo\((?P=ptr)\)\(\$v1\)\nlui \$v0, %hi\((?P<first>{IDENT})\)\nlw \$v0, %lo\((?P=first)\)\(\$v0\)\nsw \$v0, 4\(\$v1\)\nlui \$v1, %hi\((?P=ptr)\)\nlw \$v1, %lo\((?P=ptr)\)\(\$v1\)\nlui \$v0, %hi\((?P<second>{IDENT})\)\nlw \$v0, %lo\((?P=second)\)\(\$v0\)\nsw \$v0, \(\$v1\)\njr \$ra\naddiu \$v0, \$zero, 1\Z"
    ))
}

fn word_address_writeback(source: &[char], name: &[char], header: &[char], rows: &[Row], resolve: Resolve) -> Option<Option<Text>> {
    let mut destinations: Vec<Text> = vec![];
    let add_re = re(r"addu (\$\w+), \1, (\$\w+)\Z");
    let hi_re = re(&format!(r"lui \$at, %hi\(({IDENT})\)\Z"));
    for i in 0..rows.len().saturating_sub(2) {
        let (add, high, store) = (&rows[i], &rows[i + 1], &rows[i + 2]);
        let Some(t) = add_re.match_at(&add.1, 0) else { continue };
        let Some(sy) = hi_re.match_at(&high.1, 0) else { continue };
        let (base, stride) = (group(&add.1, &t, 1).to_vec(), group(&add.1, &t, 2).to_vec());
        let symbol = group(&high.1, &sy, 1).to_vec();
        if base == stride || high.1 != high.2 {
            continue;
        }
        if add.2 != cs(&format!("addu {}, {}, {}", st(&stride), st(&base), st(&stride))) {
            continue;
        }
        let low = format!("%lo({})($at)", st(&symbol));
        if store.1 != cs(&format!("sw {}, {low}", st(&base))) || store.2 != cs(&format!("sw {}, {low}", st(&stride))) {
            continue;
        }
        destinations.push(symbol);
    }
    if destinations.len() != 1 {
        return Some(None);
    }
    let Some(part) = view(source, name) else { return Some(None) };
    let symbol = destinations[0].clone();
    let target_address = resolve.and_then(|r| r(&symbol));
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(slice(&part.clean, 0, part.opening));
    let pattern = re_m(&format!(
        r"^(?P<indent>[ \t]*)(?P<global>{IDENT})\s*=\s*(?P<base>{IDENT})\s*\+\s*(?P<stride>[A-Za-z_0-9()<>+* \t]+?)\s*;"
    ));
    let mut choices = vec![];
    for hit in finditer(&pattern, &part.clean, part.opening + 1, part.end) {
        let clean = &part.clean;
        let (indent, dest, base, stride) = (group(clean, &hit, 1), group(clean, &hit, 2), group(clean, &hit, 3), group(clean, &hit, 4));
        if dest != symbol.as_slice() {
            // `target_address is None or resolve(dest) != target_address`
            let same = match (target_address, resolve) {
                (Some(t), Some(r)) => r(dest) == Some(t),
                _ => false,
            };
            if !same {
                continue;
            }
        }
        if re(&format!(r"\bextern\s+(?:s32|u32)\s+{}\s*;", st(dest))).search(&context, 0).is_none() {
            continue;
        }
        let stripped = super::csource::strip(stride);
        let stride_re = re(&format!(
            r"\(*\s*\(*\s*{IDENT}\s*\+\s*1\s*\)\s*<<\s*\d+\s*\)*(?:\s*<<\s*\d+\s*\)*)?\Z"
        ));
        if stride_re.match_at(stripped, 0).is_none() {
            continue;
        }
        let b = st(base);
        let refs = re(&format!(r"(?<![\w.>]){b}\b"));
        let prefix = slice(clean, part.opening, hit[0].unwrap());
        let suffix = slice(clean, hit[1].unwrap(), part.end);
        if refs.find_all(prefix).len() != 2
            || re(&format!(r"(?&)\s*\(*\s*{b}\b")).search(part.body(), 0).is_some()
            || re_m(&format!(r"^[ \t]*u32\s+{b}\s*;")).search(prefix, 0).is_none()
            || re(&format!(r"\b{b}\s*=\s*\(*\s*\*\s*\(+\s*u32\s*\*\s*\)")).search(prefix, 0).is_none()
        {
            continue;
        }
        if let Some(later) = refs.search(suffix, 0) {
            let rest = slice(suffix, later[1].unwrap(), suffix.len());
            let Some(ow) = re(r"\s*=(?!=)([^;]+);").match_at(rest, 0) else { continue };
            let before = slice(suffix, 0, later[0].unwrap());
            if refs.search(group(rest, &ow, 1), 0).is_some()
                || re(r"(?:[^;{}#]*;)*\s*\Z").match_at(before, 0).is_none()
                || re(r"\b(?:if|else|goto|return|switch|for|while|do)\b").search(before, 0).is_some()
            {
                continue;
            }
        }
        if re_m(&format!(r"^[ \t]*#\s*define\s+(?:{b}|{})\b", st(dest))).search(&context, 0).is_some() {
            continue;
        }
        if re(r"/[*/]").search(slice(source, hit[0].unwrap(), hit[1].unwrap()), 0).is_some() {
            continue;
        }
        let text = format!("{}{} += {}; {} = {};", st(indent), b, st(stride), st(dest), b);
        choices.push((hit[0].unwrap(), hit[1].unwrap(), cs(&text)));
    }
    Some(if choices.len() == 1 { Some(edit(source, &choices)) } else { None })
}

/// `variants(source, name, header, rows, resolve=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row], resolve: Resolve) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    if let Some(candidate) = word_address_writeback(source, name, header, rows, resolve)? {
        if !candidate.is_empty() {
            return Some(vec![("measured_word_address_writeback".to_string(), candidate)]);
        }
    }
    let Some(resolve) = resolve else { return none };
    if rows.len() != 12 {
        return none;
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target = normalized_integer_lines(&lefts)?.join(&'\n');
    let tre = target_re();
    let observed = tre.match_at(&target, 0);
    let mut changes: Vec<Vec<Text>> = vec![];
    for r in rows.iter().filter(|r| r.0 != [' ']) {
        changes.push(normalized_integer_lines(&[r.1.clone(), r.2.clone()])?);
    }
    let o = |k: &str| group(&target, observed.as_ref().unwrap(), tre.names[k]).to_vec();
    let Some(_) = observed else { return none };
    let want = cs(&format!("lui $v0, %hi({})", st(&o("second"))));
    if !changes.iter().any(|c| c.len() == 2 && c[0] == want && c[1].is_empty()) {
        return none;
    }
    let Some(mut part) = view(source, name) else { return none };
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|x| *x != 0) else { return none };
    part.end = end;
    let body_text = collapse(part.body());
    let sh = shape(SOURCE, &["pointer", "first", "second"]);
    let draft = sh.match_at(&body_text, 0);
    let sig = re(&format!(r"\bs32 {}\(void\)\s*$", e(name))).search(slice(&part.clean, 0, part.opening), 0);
    let (Some(draft), Some(sig)) = (draft, sig) else { return none };
    if re(r"\bvolatile\b").search(part.body(), 0).is_some() {
        return none;
    }
    let mut context = part.clean.clone();
    context.push('\n');
    context.extend(blank(header));
    let names = [o("ptr"), o("first"), o("second")];
    if names[0] == names[1] || names[0] == names[2] || names[1] == names[2] {
        return none;
    }
    if names.iter().any(|s| re(&format!(r"\b{}\b", e(s))).search(&context, 0).is_some()) {
        return none;
    }
    let addresses: Vec<Option<i128>> = names.iter().map(|s| resolve(s)).collect();
    if addresses.iter().any(|a| a.is_none()) {
        return none;
    }
    let addrs: Vec<i128> = addresses.iter().map(|a| a.unwrap()).collect();
    if addrs[0] == addrs[1] || addrs[0] == addrs[2] || addrs[1] == addrs[2] || addrs.iter().any(|a| a.rem_euclid(4) != 0) {
        return none;
    }
    let d = |k: &str| group(&body_text, &draft, sh.names[k]).to_vec();
    for (symbol, base, offset) in [(&names[0], d("owner"), d("pointer")), (&names[1], d("data"), d("first")), (&names[2], d("data"), d("second"))] {
        let Some(address) = resolve(&base) else { return none };
        if Some(address + integer(&offset)?) != resolve(symbol) {
            return none;
        }
    }
    let (owner, data) = (st(&d("owner")), st(&d("data")));
    let pointer = cs(&format!("M2C_FIELD(&{owner}, void **, {})", st(&d("pointer"))));
    let first = cs(&format!("M2C_FIELD(&{data}, s32 *, {})", st(&d("first"))));
    let second = cs(&format!("M2C_FIELD(&{data}, s32 *, {})", st(&d("second"))));
    let body = slice(source, part.opening + 1, part.end - 1);
    if count_sub(body, &pointer) != 2 || count_sub(body, &first) != 1 || count_sub(body, &second) != 1 {
        return none;
    }
    let body = replace_sub(&replace_sub(&replace_sub(body, &pointer, &names[0]), &first, &names[1]), &second, &names[2]);
    let decl = format!("extern void * volatile {};\nextern s32 {};\nextern s32 {};\n\n", st(&names[0]), st(&names[1]), st(&names[2]));
    let at = sig[0].unwrap();
    let fixed = edit(source, &[(at, at, cs(&decl)), (part.opening + 1, part.end - 1, body)]);
    Some(vec![("measured_relocated_pointer_stores".to_string(), fixed)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_global_stores.variants" => {
            if a.len() != 5 || a[..4].iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let rows: Vec<Row> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            let table: Option<Vec<(Text, i128)>> = (a[4] != "none" && a[4] != "[]").then(|| {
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
