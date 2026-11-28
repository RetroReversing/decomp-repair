//! measured_byte_loop_key.py: stage a measured comparison address and recover a byte-sized loop read.
//! `resolve` is the Python callback (name -> address or `None`) as a closure; `None` for it answers `[]`.
//! Domain: an offset that does not fit an `i128` makes `variants` answer `None` (keep the Python), when it is reached;
//! a non-ASCII hexadecimal digit in a row (`normalized_integer_lines`) does too.
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{finditer, re, re_m, Edit};
use super::wave3_m_util::{grp, span};
use super::{cs, escape};

type Text = Vec<char>;
type Row = (Text, Text, Text);

const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";
const FAMILY: &str = "measured_byte_loop_key";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `variants(source, name, header, rows, flags, resolve)`.
pub fn variants(
    source: &[char],
    name: &[char],
    header: &[char],
    rows: &[Row],
    flags: Option<&[Text]>,
    resolve: Option<&dyn Fn(&[char]) -> Option<i128>>,
) -> Option<Vec<(Text, Text)>> {
    let none = Some(vec![]);
    let has = |f: &str| flags.map_or(false, |l| l.iter().any(|x| *x == cs(f)));
    let Some(resolve) = resolve else { return none };
    if !(has("-mgp32") || has("-mabi=32")) || ["-m64", "-mgp64", "-mabi=64", "-mabi=n32", "-mabi=eabi"].iter().any(|f| has(f)) {
        return none;
    }
    let side = |s: usize| -> Option<Text> {
        let lines: Vec<Text> = rows.iter().map(|r| if s == 1 { r.1.clone() } else { r.2.clone() }).filter(|t| !t.is_empty()).collect();
        let n = normalized_integer_lines(&lines)?;
        Some(n.join(&'\n'))
    };
    let target = side(1)?;
    let candidate = side(2)?;
    let target_re = re(&format!(
        r"lui \$s4, %hi\(({IDENT})\)\naddiu \$s4, \$s4, %lo\(\1\)\nmove \$s1, \$zero\nlui \$v0, %hi\(({IDENT})\)\nlw \$v0, %lo\(\2\)\(\$v0\)\naddu \$v0, \$s1, \$v0\nlbu \$v0, \(\$v0\)\nbnel \$v0, \$s4, \d+"
    ));
    let Some(measured) = target_re.search(&target, 0) else { return none };
    if !super::pattern_repairs::contains(&candidate, "lw $v0, ($v0)") {
        return none;
    }
    let (mkey, mbase) = (grp(&target, &measured, 1).unwrap().to_vec(), grp(&target, &measured, 2).unwrap().to_vec());
    if re(&format!(r"move \$s1, \$zero\nlui \$s4, %hi\({}\)", esc(&mkey))).search(&candidate, 0).is_none() {
        return none;
    }
    let Some(part) = view(source, name) else { return none };
    let body = part.body().to_vec();
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&body, 0).is_some() {
        return none;
    }
    let load = re(&format!(
        r"\*\(\s*(s32)\s*\*\s*\)\s*\(\s*({IDENT})\s*\+\s*M2C_FIELD\s*\(\s*&\s*({IDENT})\s*,\s*s32\s*\*\s*,\s*({NUMBER})\s*\)\s*\)\s*==\s*({IDENT})\b"
    ));
    let matches = finditer(&load, &body, 0, body.len());
    if matches.len() != 1 {
        return none;
    }
    let m = &matches[0];
    let g = |n: usize| grp(&body, m, n).unwrap().to_vec();
    let (index, base_name, off, key) = (g(2), g(3), g(4), g(5));
    if key != mkey {
        return none;
    }
    if index == base_name || index == key || base_name == key {
        return none;
    }
    let Some(base) = resolve(&base_name) else { return none };
    let Some(off_v) = integer(&off) else { return None };
    match resolve(&mbase) {
        Some(v) if v == base + off_v => {}
        _ => return none,
    }
    let head = &part.clean[..part.opening];
    if re(&format!(r"\bextern\s+char\s+{}\s*\[\s*\]\s*;", esc(&key))).search(head, 0).is_none() {
        return none;
    }
    let before = &body[..m[0].unwrap()];
    if re(&format!(r"\bs32\s+{}\s*;", esc(&index))).search(before, 0).is_none() {
        return none;
    }
    let inits = re(&format!(r"\b{}\s*=\s*0\s*;", esc(&index))).find_all(before);
    if inits.len() != 1 {
        return none;
    }
    let init = &inits[0];
    if re(r"\bdo\s*\{").search(&body[init[1].unwrap()..m[0].unwrap()], 0).is_none() {
        return none;
    }
    let mut hay = part.clean.clone();
    hay.push('\n');
    hay.extend_from_slice(header);
    if re(r"\b__repair_loop_key\b").search(&hay, 0).is_some() {
        return none;
    }
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    let defines = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b"));
    for d in defines.find_all(&both) {
        let w = grp(&both, &d, 1).unwrap();
        if w == &index[..] || w == &base_name[..] || w == &key[..] {
            return none;
        }
    }
    let start = part.opening + 1;
    let (ks, ke) = span(m, 1);
    let (ys, ye) = span(m, 5);
    let is = init[0].unwrap();
    let edits: Vec<Edit> = vec![
        (start, start, cs("\n    s32 __repair_loop_key;")),
        (start + is, start + is, cs(&format!("__repair_loop_key = (s32) {};\n        ", key.iter().collect::<String>()))),
        (start + ks, start + ke, cs("u8")),
        (start + ys, start + ye, cs("__repair_loop_key")),
    ];
    Some(vec![(cs(FAMILY), edit(source, &edits))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_byte_loop_key.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let flags: Option<Vec<Text>> = (a[4] != "none").then(|| items(a[4]).iter().map(|f| text(f)).collect());
            let table: Option<Vec<(Text, i128)>> = (a[5] != "none").then(|| {
                items(a[5]).iter().map(|e| { let p = items(e); (text(p[0]), p[1].parse::<i128>().unwrap()) }).collect()
            });
            let f = |n: &[char]| table.as_ref().unwrap().iter().find(|(k, _)| k == n).map(|(_, v)| *v);
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, flags.as_deref(), if table.is_some() { Some(&f) } else { None });
            let Some(r) = r else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
