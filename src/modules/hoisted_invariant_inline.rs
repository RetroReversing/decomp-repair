//! hoisted_invariant_inline.py: a loop invariant m2c named after the register the compiler hoisted it into, written where
//! it is used. Complete for every argument.
//! A value is a constant expression of numbers, unwritten parameters and addresses (`&D_800`), assigned once before the
//! loop or given in the declaration; each read gets it, cast to the local's type where that changes what it means.
use super::cs;
use super::csource::strip;
use super::display_cursor_record_repairs::statements;
use super::escape;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{find_text, finditer, group, re, slice, Edit};

type Text = Vec<char>;

const FAMILY: &str = "hoisted_invariant_inline";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";
const TYPES: [&str; 12] = ["s8", "u8", "s16", "u16", "s32", "u32", "int", "unsigned", "long", "short", "char", "signed"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}

/// `len(_assigned(body, name))`.
fn assigned(body: &[char], name: &[char]) -> usize {
    let n = esc(name);
    re(&format!(
        r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?<![\w.>])(?:\+\+|--)\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--)"
    ))
    .find_all(body)
    .len()
}

/// `_python_loops(clean, start, end)`.
pub fn loops(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let tail = re(r"\s*\([^;{}]*\)\s*;");
    for hit in finditer(&re(r"\b(?:do|while|for)\b"), clean, start, end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let word = st(&clean[hs..he]);
        if word == "while" && tail.match_at(slice(clean, he, he + 200), 0).is_some() {
            continue;
        }
        let Some(brace) = (he..end.min(clean.len())).find(|&i| clean[i] == '{') else { continue };
        if slice(clean, he, brace).contains(&';') && word != "for" {
            continue;
        }
        let (mut depth, mut i) = (0i64, brace);
        while i < end {
            depth += (clean[i] == '{') as i64;
            depth -= (clean[i] == '}') as i64;
            if depth == 0 {
                break;
            }
            i += 1;
        }
        out.push((brace, i));
    }
    out
}

/// The local's declared type, when the body declares it as a plain scalar: `u8 k;` gives `u8`, `unsigned int k = 1;` both words.
fn declared(body: &[char], name: &[char]) -> Option<String> {
    let n = esc(name);
    let pattern = re(&format!(r"(?<![\w.>])((?:{IDENT}[ \t]+)+){n}\s*(?:;|=(?!=))"));
    let hit = pattern.search(body, 0)?;
    let words = st(group(body, &hit, 1));
    let words: Vec<&str> = words.split_whitespace().filter(|w| *w != "register").collect();
    words.iter().all(|w| TYPES.contains(w)).then(|| words.join(" "))
}

/// The names a value may hold: parameters, types, and anything whose address alone is taken (`&D_800`), which is the
/// same value everywhere in the function. None when another name's value is read.
fn steady_names(value: &[char]) -> Option<(Vec<Text>, bool)> {
    let (mut read, mut address) = (vec![], false);
    for hit in re(r"\b[A-Za-z_]\w*").find_all(value) {
        let name = group(value, &hit, 0).to_vec();
        if TYPES.contains(&st(&name).as_str()) {
            continue;
        }
        let mut at = hit[0].unwrap();
        while at > 0 && value[at - 1].is_whitespace() {
            at -= 1;
        }
        let taken = at > 0 && value[at - 1] == '&' && {
            // A unary `&`: nothing that ends an operand stands before it, a cast's `)` aside.
            let before = st(strip(&value[..at - 1]));
            before.is_empty() || before.ends_with(['(', '+', '-', '*', '/', '|', '^', '=', ',']) || re(r"\(\s*[A-Za-z_]\w*\s*\**\s*\)\Z").search(&cs(&before), 0).is_some()
        };
        if taken {
            address = true;
        } else {
            read.push(name);
        }
    }
    Some((read, address))
}

/// What a read of the local becomes: the value, cast back to the local's type where writing it in place could change
/// what it means (a narrow local truncates; an address or an unsigned literal is not the local's type).
fn written(value: &[char], local_type: Option<&str>, address: bool) -> Text {
    let text = st(value);
    let number = re(r"(?:0[xX][0-9a-fA-F]+|\d+)\Z");
    let literal = number.match_at(value, 0).and_then(|_| if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) { u64::from_str_radix(hex, 16).ok() } else { text.parse().ok() });
    let narrow = match local_type {
        Some("s8") | Some("signed char") => Some(0x7f),
        Some("u8") | Some("char") | Some("unsigned char") => Some(if local_type == Some("char") { 0x7f } else { 0xff }),
        Some("s16") | Some("short") => Some(0x7fff),
        Some("u16") | Some("unsigned short") => Some(0xffff),
        _ => None,
    };
    if let Some(n) = literal {
        if narrow.map_or(true, |top| n <= top) {
            return value.to_vec();
        }
    }
    let unsigned = re(r"0[xX](?:[89a-fA-F][0-9a-fA-F]{7})\b|\b(?:0[xX][0-9a-fA-F]+|\d+)[uU]").search(value, 0).is_some();
    match local_type {
        Some(kind) if narrow.is_some() || address || unsigned => cs(&format!("(({kind}) ({text}))")),
        _ if re(IDENT).match_at(value, 0).is_some_and(|m| m[1] == Some(value.len())) => value.to_vec(),
        _ => cs(&format!("({text})")),
    }
}

struct Found {
    address: bool,
    a: usize,
    b: usize,
    local: Text,
    value: Text,
    reads: Vec<usize>,
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (start, end) = (part.opening + 1, part.end - 1);
    let Some(sig) = re(&format!(r"\b{}\s*\(([^)]*)\)", esc(name))).search(&clean[..(part.opening + 1).min(clean.len())], 0) else { return vec![] };
    if re(r"\b(?:volatile|asm|goto)\b").search(slice(clean, part.opening, part.end), 0).is_some() {
        return vec![];
    }
    let params_text = group(clean, &sig, 1).to_vec();
    let mut parameters: Vec<Text> = vec![];
    for m in re(&format!(r"({IDENT})\s*(?:,|\Z)")).find_all(&params_text) {
        let p = group(&params_text, &m, 1).to_vec();
        if !TYPES.contains(&st(&p).as_str()) && !parameters.contains(&p) {
            parameters.push(p);
        }
    }
    let body = slice(clean, start, end);
    let spans = statements(clean, start, end);
    let lps = loops(clean, start, end);
    let plain = re(&format!(r"({IDENT})\s*=(?!=)\s*([^;]+);\Z"));
    let decl = re(&format!(r"(?:{IDENT}\s+)+\**\s*({IDENT})\s*;\Z"));
    let weird = re(r"[.]\d|\d[.]|\d[fF]\b|->|\[|\*\s*\w|\(\s*(?:f32|f64|float|double)");
    let call = re(&format!(r"\b(?!(?:{})\b){IDENT}\s*\(", TYPES.join("|")));
    let mut found: Vec<Found> = vec![];
    let initialized = re(&format!(r"(?:{IDENT}\s+)+({IDENT})\s*=(?!=)\s*([^;,{{}}]+);\Z"));
    for &(a, b) in &spans {
        let text = &clean[a..b];
        let (m, declaration) = match plain.match_at(text, 0) {
            Some(m) if decl.match_at(text, 0).is_none() => (m, false),
            _ => match initialized.match_at(text, 0) {
                Some(m) => (m, true),
                None => continue,
            },
        };
        let local = group(text, &m, 1).to_vec();
        let value = strip(group(text, &m, 2)).to_vec();
        if parameters.contains(&local) || assigned(body, &local) != 1 || re(&format!(r"(?&)\s*{}\b", esc(&local))).search(body, 0).is_some() {
            continue;
        }
        let Some((names, address)) = steady_names(&value) else { continue };
        // A declaration's initializer is only a constant: a parameter's copy there is how the source often holds it.
        if declaration && !names.is_empty() {
            continue;
        }
        if address && declared(body, &local).is_none() {
            continue;
        }
        let numbers = re(r"\b0[xX][0-9a-fA-F]+\b").find_all(&value);
        let mut unnumbered = value.clone();
        for n in &numbers {
            for c in &mut unnumbered[n[0].unwrap()..n[1].unwrap()] {
                *c = '0';
            }
        }
        if !names.iter().all(|n| parameters.contains(n)) || names.iter().any(|p| assigned(body, p) != 0) || weird.search(&unnumbered, 0).is_some() {
            continue;
        }
        if call.search(&value, 0).is_some() || value.len() > 80 {
            continue;
        }
        let region = slice(clean, b, end);
        let reads: Vec<usize> = re(&format!(r"(?<![\w.>]){}\b", esc(&local)))
            .find_all(region)
            .iter()
            .filter(|r| clean.get(b + r[1].unwrap()) != Some(&'('))
            .map(|r| b + r[0].unwrap())
            .collect();
        let inside = reads.iter().any(|&r| lps.iter().any(|&(lo, hi)| lo < r && r < hi && lo > b));
        if reads.is_empty() || !inside || lps.iter().any(|&(lo, hi)| lo < a && a < hi) {
            continue;
        }
        found.push(Found { address, a, b, local, value, reads });
    }
    if found.is_empty() {
        return vec![];
    }
    let mut choices: Vec<Vec<&Found>> = vec![];
    if found.len() > 1 {
        choices.push(found.iter().collect());
    }
    for f in &found {
        choices.push(vec![f]);
    }
    let decl_full = re(&format!(r"(?:{IDENT}\s+)+\**\s*({IDENT})\s*;\Z"));
    let mut out: Vec<(String, Text)> = vec![];
    for chosen in choices {
        let mut edits: Vec<Edit> = vec![];
        for f in chosen {
            let rep = written(&f.value, declared(body, &f.local).as_deref(), f.address);
            for &r in &f.reads {
                let rep = rep.clone();
                edits.push((r, r + f.local.len(), rep));
            }
            let line = source[..f.a.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let stop = find_text(source, &cs("\n"), f.b);
            let stop_plus = stop.map_or(0, |s| s + 1);
            let tail_end = stop.unwrap_or(source.len());
            let whole = strip(slice(source, line, f.a)).is_empty() && strip(slice(source, f.b, tail_end)).is_empty();
            edits.push(if whole { (line, stop_plus, vec![]) } else { (f.a, f.b, vec![]) });
            for &(d0, d1) in spans.iter().filter(|s| s.0 != f.a) {
                let text = slice(clean, d0, d1);
                if let Some(dm) = decl_full.match_at(text, 0) {
                    if group(text, &dm, 1) == f.local.as_slice() {
                        let line = source[..d0.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                        let stop = find_text(source, &cs("\n"), d1).map_or(0, |s| s + 1);
                        edits.push((line, stop, vec![]));
                    }
                }
            }
        }
        let text = edit(source, &edits);
        if text != source && !out.iter().any(|(_, t)| *t == text) {
            out.push((FAMILY.to_string(), text));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "hoisted_invariant_inline.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn constants_and_addresses_go_back_into_the_loop() {
        let kids = one("void f(void) {\n    s32 k = 0xFF;\n    s32 base;\n    base = ((s32) &D_1 & 0x03FFFFFF) + 0x80000000;\n    while (1) {\n        g(p() != k, base);\n    }\n}\n");
        assert_eq!(kids[0], "void f(void) {\n    while (1) {\n        g(p() != 0xFF, ((s32) (((s32) &D_1 & 0x03FFFFFF) + 0x80000000)));\n    }\n}\n");
    }

    #[test]
    fn a_narrow_local_keeps_its_cast_and_a_read_name_declines() {
        let kids = one("void f(s32 a) {\n    u8 k;\n    k = a + 1;\n    while (1) {\n        g(k);\n    }\n}\n");
        assert!(kids[0].contains("g(((u8) (a + 1)))"), "{kids:?}");
        assert!(one("void f(void) {\n    s32 k;\n    k = D_1;\n    while (1) {\n        g(k);\n    }\n}\n").is_empty());
        assert!(one("void f(void) {\n    s32 k;\n    k = m & n;\n    while (1) {\n        g(k);\n    }\n}\n").is_empty());
    }
}
