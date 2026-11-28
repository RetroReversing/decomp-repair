//! measured_kmc_call_stores.py: measured KMC candidates around published fields and call delay slots.
//! `resolve` is the Python callback (name -> address or None), here a closure; `None` for it is the Python's `None`.
//! Domain: an offset or field literal Python's `int(text, 0)` rejects (`010`) or too large answers `None` ("keep the
//! Python") when it is reached.
use super::integer_repair_support::{edit, integer, view, View, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, py_int, re, slice, span, Edit};
use super::{cs, escape};
use crate::pyre::Regex;

type Text = Vec<char>;
/// A measured row `(mark, left, right)`.
pub type Row = (Text, Text, Text);

/// `re.compile(p).fullmatch` as a pattern: `(?:p)\Z`, group numbers and names unchanged.
fn full(p: &str) -> Regex {
    re(&format!(r"(?:{p})\Z"))
}

fn g<'a>(t: &'a [char], m: &[Option<usize>], r: &Regex, name: &str) -> &'a [char] {
    let (a, b) = span(m, r.names[name]);
    &t[a..b]
}

fn lines_of(items: &[&[char]]) -> Option<Vec<Text>> {
    let v: Vec<Text> = items.iter().map(|x| x.to_vec()).collect();
    normalized_integer_lines(&v)
}

fn same(got: &Option<Vec<Text>>, want: &[&str]) -> bool {
    match got {
        Some(g) => g.len() == want.len() && g.iter().zip(want).all(|(a, b)| *a == cs(b)),
        None => false,
    }
}

/// `variants(source, name, header, rows, resolve=None)`.
pub fn variants(
    source: &[char],
    name: &[char],
    header: &[char],
    rows: &[Row],
    resolve: Option<&dyn Fn(&[char]) -> Option<i128>>,
) -> Option<Vec<(Text, Text)>> {
    if rows.len() != 14 && rows.len() != 19 {
        return Some(vec![]);
    }
    let differences: Vec<(&Text, &Text)> = rows.iter().filter(|r| r.0 != [' ']).map(|r| (&r.1, &r.2)).collect();
    if differences.len() != 2 {
        return Some(vec![]);
    }
    let lefts: Vec<&[char]> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| &r.1[..]).collect();
    let target: Text = lines_of(&lefts)?.join(&'\n');
    let publish = re(&format!(
        r"lw \$a0, (?P<field>\d+)\(\$s0\)\nlui \$at, %hi\((?P<dest>{IDENT})\)\nsw \$s0, %lo\((?P=dest)\)\(\$at\)\njal (?P<call>{IDENT})\nnop\nmove \$v0, \$s0"
    ));
    let yield_rx = re(&format!(
        r"lui \$v1, %hi\((?P<owner>{IDENT})\)\nlw \$v1, %lo\((?P=owner)\)\(\$v1\)\nlui \$a0, %hi\((?P<queue>{IDENT})\)\naddiu \$a0, \$a0, %lo\((?P=queue)\)\naddiu \$a1, \$zero, (?P<value>\d+)\nmove \$s0, \$v0\njal (?P<call>{IDENT})\nsh \$a1, (?P<offset>\d+)\(\$v1\)\njal (?P<restore>{IDENT})\nmove \$a0, \$s0"
    ));
    let pairs = |d: &[(&Text, &Text)]| -> Vec<Option<Vec<Text>>> { d.iter().map(|(l, r)| lines_of(&[&l[..], &r[..]])).collect() };
    let publish_hit = if resolve.is_some() { publish.search(&target, 0) } else { None };
    let (is_publish, hit) = if let Some(h) = publish_hit {
        let whole: Text = slice(&target, span(&h, 0).0, span(&h, 0).1).to_vec();
        let load: String = whole.split(|&c| c == '\n').next().unwrap().iter().collect();
        let got = pairs(&differences);
        if got.iter().any(|x| x.is_none()) {
            return None;
        }
        if !(same(&got[0], &[&load, ""]) && same(&got[1], &["nop", &load])) {
            return Some(vec![]);
        }
        (true, h)
    } else if let Some(h) = yield_rx.search(&target, 0) {
        let offset: String = g(&target, &h, &yield_rx, "offset").iter().collect();
        let value: String = g(&target, &h, &yield_rx, "value").iter().collect();
        let store = format!("sh $a1, {offset}($v1)");
        let got = pairs(&differences);
        if got.iter().any(|x| x.is_none()) {
            return None;
        }
        if !(same(&got[0], &["", &store]) && same(&got[1], &[&store, &format!("addiu $a1, $zero, {value}")])) {
            return Some(vec![]);
        }
        (false, h)
    } else {
        return Some(vec![]);
    };
    let Some(mut part) = view(source, name) else { return Some(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return Some(vec![]) };
    if end == 0 {
        return Some(vec![]);
    }
    part.end = end;
    let fixed = if is_publish {
        publish_load(&part, name, header, resolve.unwrap(), &target, &hit, &publish)?
    } else {
        stage_halfword(&part, name, header, &target, &hit, &yield_rx)?
    };
    let family = if is_publish { "measured_load_before_publishing_pointer" } else { "measured_staged_call_halfword" };
    Some(match fixed {
        Some(f) if !f.is_empty() => vec![(cs(family), f)],
        _ => vec![],
    })
}

fn contains(hay: &[char], needle: &str) -> bool {
    let n = cs(needle);
    hay.windows(n.len()).any(|w| w == &n[..])
}

/// `_publish_load`: `Some(None)` is the Python's `None`; the outer `None` hands back.
fn publish_load(
    part: &View,
    name: &[char],
    header: &[char],
    resolve: &dyn Fn(&[char]) -> Option<i128>,
    target: &[char],
    hit: &[Option<usize>],
    publish: &Regex,
) -> Option<Option<Text>> {
    let local = "__repair_publish_field";
    let mut both = part.source.clone();
    both.extend_from_slice(header);
    if contains(&both, local) {
        return Some(None);
    }
    let src_rx = full(&format!(
        r"\s*(?P<store>M2C_FIELD\(&(?P<owner>{IDENT}), void \*\*, (?P<offset>{NUMBER})\) = (?P<input>{IDENT});)\s*(?P<call>{IDENT})\((?P<load>M2C_FIELD\((?P=input), s32 \*, (?P<field>{NUMBER})\))\);\s*return (?P=input);\s*"
    ));
    let sig_rx = re(&format!(r"\bvoid\s*\*\s*{}\(void \*({IDENT})\)\s*$", escape(name).iter().collect::<String>()));
    let body = part.body();
    let source = src_rx.match_at(body, 0);
    let signature = sig_rx.search(slice(&part.clean, 0, part.opening), 0);
    let (Some(source), Some(signature)) = (source, signature) else { return Some(None) };
    let clean_head = slice(&part.clean, 0, part.opening);
    if g(body, &source, &src_rx, "input") != &clean_head[span(&signature, 1).0..span(&signature, 1).1]
        || g(body, &source, &src_rx, "call") != g(target, hit, publish, "call")
    {
        return Some(None);
    }
    let Some(addr) = resolve(g(body, &source, &src_rx, "owner")) else { return Some(None) };
    let offset = integer(g(body, &source, &src_rx, "offset"))?;
    if Some(addr + offset) != resolve(g(target, hit, publish, "dest")) {
        return Some(None);
    }
    let field = integer(g(body, &source, &src_rx, "field"))?;
    if field != py_int(g(target, hit, publish, "field"), 10)? {
        return Some(None);
    }
    let start = part.opening + 1;
    let (ls, le) = span(&source, src_rx.names["load"]);
    let load: Text = body[ls..le].to_vec();
    let edits: Vec<Edit> = vec![
        (start, start, cs(&format!("\n    s32 {local} = {};", load.iter().collect::<String>()))),
        (start + ls, start + le, cs(local)),
    ];
    Some(Some(edit(&part.source, &edits)))
}

fn stage_halfword(part: &View, name: &[char], header: &[char], target: &[char], hit: &[Option<usize>], yield_rx: &Regex) -> Option<Option<Text>> {
    let local = "__repair_call_halfword";
    let src_rx = full(&format!(
        r"\s*s32 (?P<saved>{IDENT});\s*(?P=saved) = (?P<save>{IDENT})\(\);\s*(?P<store>M2C_FIELD\((?P<owner>{IDENT}), s16 \*, (?P<offset>{NUMBER})\) = (?P<value>{NUMBER});)\s*(?P<call>{IDENT})\(&(?P<queue>{IDENT}), (?P<valuearg>{NUMBER})\);\s*(?P<restore>{IDENT})\((?P=saved)\);\s*"
    ));
    let body = part.body();
    let source = src_rx.match_at(body, 0);
    let mut both = part.source.clone();
    both.extend_from_slice(header);
    let Some(source) = source else { return Some(None) };
    if contains(&both, local) {
        return Some(None);
    }
    let sig = re(&format!(r"\bvoid\s+{}\(void\)\s*$", escape(name).iter().collect::<String>()));
    if sig.search(slice(&part.clean, 0, part.opening), 0).is_none() {
        return Some(None);
    }
    for key in ["owner", "call", "queue", "restore"] {
        if g(body, &source, &src_rx, key) != g(target, hit, yield_rx, key) {
            return Some(None);
        }
    }
    let value = py_int(g(target, hit, yield_rx, "value"), 10)?;
    let offset = py_int(g(target, hit, yield_rx, "offset"), 10)?;
    if integer(g(body, &source, &src_rx, "value"))? != value
        || integer(g(body, &source, &src_rx, "valuearg"))? != value
        || integer(g(body, &source, &src_rx, "offset"))? != offset
    {
        return Some(None);
    }
    let start = part.opening + 1;
    let (ss, _) = span(&source, src_rx.names["store"]);
    let (vs, ve) = span(&source, src_rx.names["value"]);
    let valtext: String = body[vs..ve].iter().collect();
    let edits: Vec<Edit> = vec![
        (start, start, cs(&format!("\n    s32 {local};"))),
        (start + ss, start + ss, cs(&format!("{local} = {valtext};\n    "))),
        (start + vs, start + ve, cs(local)),
    ];
    Some(Some(edit(&part.source, &edits)))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_call_stores.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let table: Option<Vec<(Text, i128)>> = (a[4] != "none").then(|| {
                items(a[4]).iter().map(|e| { let p = items(e); (text(p[0]), p[1].parse::<i128>().unwrap()) }).collect()
            });
            let f = |n: &[char]| table.as_ref().unwrap().iter().find(|(k, _)| k == n).map(|(_, v)| *v);
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, if table.is_some() { Some(&f) } else { None });
            let Some(r) = r else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
