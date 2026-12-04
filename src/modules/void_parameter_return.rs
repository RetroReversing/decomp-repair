//! void_parameter_return.py: a `void` function whose target hands its incoming parameter back in `$v0` is declared to return it.
//! Complete for every argument. The MIPS flow sets (`mips_regions.STORES|CONDITIONAL|JUMPS|CALLS`) are spelled out here.
use super::csource::{splitlines, strip, sub};
use super::integer_repair_support::{edit, split_args, view, IDENT};
use super::pattern_repairs::{group, re, re_m, rstrip, slice, span};
use super::returned_register_local::returned_register;
use super::{cs, escape};
use crate::pyre::Regex;

type Text = Vec<char>;

const FAMILY: &str = "void_parameter_return";
const SCALARS: [&str; 11] = ["s32", "u32", "int", "unsigned", "unsigned int", "signed int", "s32_bool", "long", "unsigned long", "vs32", "vu32"];
const STORES: &str = "sb sh sw sd swc1 sdc1";
const CONDITIONAL: &str = "beq bne beqz bnez bgtz blez bltz bgez beql bnel beqzl bnezl bgtzl blezl bltzl bgezl bc1t bc1f bc1tl bc1fl";
const JUMPS: &str = "b j jr";
const CALLS: &str = "jal jalr bal bgezal bltzal bgezall bltzall";
const EXTRA: &str = "swl swr sc sdl sdr swc2 mtc1 dmtc1 mtc0 ctc1 mthi mtlo mult multu div divu teq tne tlt tge nop";

fn within(set: &str, op: &str) -> bool { set.split(' ').any(|w| w == op) }
fn not_written(op: &str) -> bool {
    [STORES, CONDITIONAL, JUMPS, CALLS, EXTRA].iter().any(|s| within(s, op))
}

fn esc(t: &[char]) -> String { escape(t).iter().collect() }

fn fm(p: &str, t: &[char]) -> Option<(Regex, Vec<Option<usize>>)> {
    let r = re(&format!(r"(?:{p})\Z"));
    let c = r.match_at(t, 0)?;
    Some((r, c))
}

fn starts_with_any(t: &[char], ps: &[&str]) -> bool {
    ps.iter().any(|p| t.starts_with(&cs(p)))
}

/// `_rows(asm)`: (`op`, `args`) per instruction, `("label", "")` per label.
fn rows(asm: &[char]) -> Vec<(String, String)> {
    let label = re(r"^\s*(?:\.?[\w.$]+):\s*$");
    let line_re = re(r"^\s*(?:/\*.*?\*/)?\s*(?P<op>[a-z][\w.]*)\s*(?P<args>[^\n]*)$");
    let mut out = vec![];
    for line in splitlines(asm) {
        let st = strip(line);
        if starts_with_any(st, &["glabel", "endlabel", "."]) && st.last() != Some(&':') { continue; }
        if label.match_at(line, 0).is_some() && !st.starts_with(&cs("/*")) {
            out.push(("label".to_string(), String::new()));
            continue;
        }
        if let Some(hit) = line_re.match_at(line, 0) {
            let op: String = group(line, &hit, line_re.names["op"]).iter().collect();
            if !op.ends_with(':') && !st.starts_with(&cs(".")) {
                let args: String = strip(group(line, &hit, line_re.names["args"])).iter().collect();
                out.push((op, args));
            }
        }
    }
    out
}

/// `incoming_parameter(asm)`.
pub fn incoming_parameter(asm: &[char]) -> Option<usize> {
    let register = returned_register(asm)?;
    let rc = cs(&register);
    if !(rc.len() == 2 && rc[0] == 'a' && ('0'..='3').contains(&rc[1])) { return None; }
    let rows = rows(asm);
    let returns: Vec<usize> = rows.iter().enumerate().filter(|(_, (op, a))| op == "jr" && a == "$ra").map(|(i, _)| i).collect();
    if returns.len() != 1 { return None; }
    let v0 = re(r"\$v0\b");
    let mut copy = None;
    for i in (0..=returns[0] + 1).rev() {
        if i >= rows.len() { continue; }
        let (op, args) = &rows[i];
        if op == "label" { return None; }
        if !not_written(op) && v0.match_at(&cs(args), 0).is_some() { copy = Some(i); break; }
    }
    let copy = copy?;
    let reg = re(&format!(r"\${register}\b"));
    for (op, args) in &rows[..copy] {
        if within(CALLS, op) || (!not_written(op) && op != "label" && reg.match_at(&cs(args), 0).is_some()) { return None; }
    }
    Some((rc[1] as u8 - b'0') as usize)
}

fn parameters(text: &[char]) -> Vec<Text> {
    let text = strip(text);
    if text.is_empty() || text == cs("void") { return vec![]; }
    split_args(text).into_iter().map(|(a, b)| strip(&text[a..b]).to_vec()).collect()
}

fn changed(body: &[char], arg: &[char]) -> bool {
    let a = esc(arg);
    let pat = re(&format!(r"(?<![\w.>])(?:(?:\+\+|--)\s*{a}\b|{a}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=)))"));
    for hit in pat.find_all(body) {
        let (s, e) = span(&hit, 0);
        let before = rstrip(&body[..s]);
        let m = &body[s..e];
        if !matches!(before.last(), Some('*' | ')')) || starts_with_any(m, &["++", "--"]) { return true; }
    }
    re(&format!(r"(?<![\w)\]])&\s*{a}\b")).search(body, 0).is_some()
}

fn join_words(t: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in t.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() { out.push(' '); }
        out.extend_from_slice(w);
    }
    out
}

fn spaced_stars(t: &[char]) -> Text {
    let mut o = vec![];
    for &c in t { if c == '*' { o.extend(cs(" * ")); } else { o.push(c); } }
    join_words(&o)
}

fn word(kind: &[char]) -> bool {
    let kind = spaced_stars(kind);
    kind.contains(&'*') || SCALARS.iter().any(|s| cs(s) == kind)
}

fn ends_in_return(body: &[char]) -> bool {
    let b = rstrip(body);
    let tail = rstrip(if b.len() >= 2 { &b[1..b.len() - 1] } else { &[] });
    let Some(last) = re(r"\breturn\b[^;{}]*;$").search(tail, 0) else { return false };
    let before = rstrip(&tail[..last[0].unwrap()]);
    let depth = before.iter().filter(|&&c| c == '{').count() as i64 - before.iter().filter(|&&c| c == '}').count() as i64;
    depth == 0 && matches!(before.last(), None | Some(';' | '{' | '}'))
}

/// `variants(source, name, asm, header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(index) = incoming_parameter(asm) else { return vec![] };
    let Some(part) = view(source, name) else { return vec![] };
    let n = esc(name);
    let before = rstrip(slice(&part.clean, 0, part.opening)).to_vec();
    let head_re = re(&format!(r"(?P<result>[^;{{}}]*?)\b{n}\s*\((?P<params>[^()]*)\)\s*$"));
    let Some(head) = head_re.search(&before, 0) else { return vec![] };
    let result = group(&before, &head, head_re.names["result"]).to_vec();
    let Some(void) = re(r"\bvoid\s*$").search(&result, 0) else { return vec![] };
    let void_at = void[0].unwrap();
    let lead = &result[..void_at];
    let lead_line = match lead.iter().rposition(|&c| c == '\n') { Some(p) => &lead[p + 1..], None => lead };
    if fm(r"\s*(?:(?:static|inline|extern)\s+)*", lead_line).is_none() { return vec![]; }
    if re(&format!(r"\bvoid\s+{n}\s*\(")).search(header, 0).is_some() { return vec![]; }
    let params = parameters(group(&before, &head, head_re.names["params"]));
    let ident_end = re(&format!(r"{IDENT}\s*$"));
    if index >= params.len() || !params[..=index].iter().all(|p| word(&sub(&ident_end, p, &[]))) { return vec![]; }
    let Some((dr, declared)) = fm(&format!(r"(?P<type>.*?[\s*])(?P<name>{IDENT})\s*"), &params[index]) else { return vec![] };
    let spelled = join_words(group(&params[index], &declared, dr.names["type"]));
    let arg = group(&params[index], &declared, dr.names["name"]).to_vec();
    let kind = spaced_stars(&spelled);
    let pointer = kind.contains(&'*');
    let body0 = slice(&part.clean, part.opening, part.end);
    if changed(body0, &arg) { return vec![]; }
    let mut forms: Vec<(Text, Text)> = vec![];
    if pointer { forms.push((spelled.clone(), arg.clone())); }
    let plain = ["s32", "int", "signed int"].iter().any(|k| cs(k) == kind);
    forms.push((cs("s32"), if plain { arg.clone() } else { [cs("(s32) "), arg.clone()].concat() }));
    let result_at = head[2 * head_re.names["result"]].unwrap() + void_at;
    let proto_re = re_m(&format!(r"^[ \t]*(?:extern[ \t]+)?void(?=\s+{n}\s*\([^;{{}}]*\)\s*;)"));
    let protos = proto_re.find_all(slice(&part.clean, 0, part.opening));
    let mut out: Vec<(String, Text)> = vec![];
    for (new_type, value) in forms {
        let mut edits: Vec<(usize, usize, Text)> = vec![(result_at, result_at + 4, new_type.clone())];
        for m in &protos { let e = m[1].unwrap(); edits.push((e - 4, e, new_type.clone())); }
        let body = slice(&part.clean, part.opening, part.end);
        let ret: Text = [cs("return "), value.clone(), cs(";")].concat();
        for bare in re(r"\breturn\s*;").find_all(body) {
            edits.push((part.opening + bare[0].unwrap(), part.opening + bare[1].unwrap(), ret.clone()));
        }
        if !ends_in_return(body) {
            let close = part.opening + rstrip(body).len() - 1;
            let lead = if part.clean[close - 1] == '\n' { cs("") } else { cs("\n") };
            edits.push((close, close, [lead, cs("    "), ret.clone(), cs("\n")].concat()));
        }
        let text = edit(source, &edits);
        if text != source { out.push((FAMILY.into(), text)); }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "void_parameter_return.incoming_parameter" => Some(opt(incoming_parameter(&text(a[0])), |v| i(v))),
        "void_parameter_return.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
