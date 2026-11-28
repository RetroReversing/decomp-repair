//! code_symbol_declaration.py: a code symbol that m2c declared as data (`extern M2C_UNK func_800393F4;`) used only
//! through its address, redeclared as a function.
use super::csource::blank;
use super::integer_repair_support::{view, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, group, lstrip, re, re_m, rstrip, slice, splice, Edit};
use super::{cs, escape, rx};

type Text = Vec<char>;
const LIMIT: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn full(p: &str) -> crate::pyre::Regex {
    rx(&[&cs(&format!(r"(?:{p})\Z"))], 0)
}

fn known_as_code(name: &[char], context: &[char]) -> bool {
    full(r"func_[0-9A-Fa-f]{6,8}").match_at(name, 0).is_some()
        || re(&format!(r"(?<![\w&.>]){}\s*\(", st(&escape(name)))).search(context, 0).is_some()
}

fn ends_with(t: &[char], p: &str) -> bool {
    let p = cs(p);
    t.len() >= p.len() && t[t.len() - p.len()..] == p[..]
}

/// `_operand`: the end of the one operand after `&name +`, or `None`.
fn operand(clean: &[char], at: usize) -> Option<usize> {
    let stop = if clean.get(at) == Some(&'(') {
        close(clean, at, '(', ')').filter(|&e| e != 0)?
    } else {
        let hit = re(&format!(r"{NUMBER}|{IDENT}")).match_at(slice(clean, at, clean.len()), 0)?;
        at + hit[1].unwrap()
    };
    if re(r"\s*(?:[*/%\[.]|->|<<|>>)").match_at(slice(clean, stop, clean.len()), 0).is_some() {
        return None;
    }
    Some(stop)
}

type Uses = (Vec<usize>, Vec<(usize, usize)>);

fn uses(clean: &[char], declaration: (usize, usize), name: &[char], array: bool) -> Option<Uses> {
    let (mut addresses, mut offsets): Uses = (vec![], vec![]);
    let cast = re(r"\(\s*(?:s8|u8|char|signed\s+char|unsigned\s+char)\s*\*\s*\)\s*$");
    let star = re(r"(?:^|[(=,\[;{}])\s*\*$");
    let plus_rx = re(r"\s*\+\s*");
    for hit in re(&format!(r"(?<![\w.]){}(?!\w)", st(&escape(name)))).find_all(clean) {
        let (start, end) = (hit[0].unwrap(), hit[1].unwrap());
        if declaration.0 <= start && start < declaration.1 {
            continue;
        }
        let after = lstrip(&clean[end..]);
        let before = rstrip(&clean[..start]);
        if ends_with(before, "->") {
            return None;
        }
        if after.first() == Some(&'(') || (after.first() == Some(&'[') && array) {
            return None;
        }
        if before.last() == Some(&'&') && !ends_with(before, "&&") {
            let amp = clean[..start].iter().rposition(|&c| c == '&').unwrap();
            let before_amp = rstrip(&clean[..amp]);
            if star.search(before_amp, 0).is_some() {
                return None;
            }
            if let Some(plus) = plus_rx.match_at(&clean[end..], 0) {
                let op = operand(clean, end + plus[1].unwrap())?;
                if cast.search(before_amp, 0).is_none() {
                    offsets.push((amp, op));
                }
            }
            addresses.push(amp);
        } else if !array {
            return None;
        } else {
            addresses.push(start);
        }
    }
    if addresses.is_empty() { None } else { Some((addresses, offsets)) }
}

struct Cand {
    start: usize,
    end: usize,
    head: Text,
    name: Text,
    addresses: Vec<usize>,
    offsets: Vec<(usize, usize)>,
}

fn candidates(source: &[char], context: &[char]) -> Vec<Cand> {
    let clean = blank(source);
    let decl = re_m(&format!(
        r"^([ \t]*extern[ \t]+(?:const[ \t]+)?((?:unsigned[ \t]+|signed[ \t]+)?[A-Za-z_]\w*)[ \t]*)({IDENT})[ \t]*(\[[^\]\n]*\])?[ \t]*;"
    ));
    let data_types = full(r"M2C_UNK(?:8|16|32)?|[su](?:8|16|32)|f32|(?:unsigned|signed)[ \t]+(?:char|short|int)|char|short|int|long");
    let mut found = vec![];
    for hit in finditer(&decl, &clean, 0, clean.len()) {
        let (name, kind) = (group(&clean, &hit, 3).to_vec(), group(&clean, &hit, 2));
        if data_types.match_at(kind, 0).is_none() || !known_as_code(&name, context) {
            continue;
        }
        if re(&format!(r"\bextern[^;\n]*\b{}\s*\(", st(&escape(&name)))).search(&clean, 0).is_some() {
            continue;
        }
        let (s, e) = (hit[0].unwrap(), hit[1].unwrap());
        if let Some((addresses, offsets)) = uses(&clean, (s, e), &name, hit[8].is_some()) {
            found.push(Cand { start: s, end: e, head: group(&clean, &hit, 1).to_vec(), name, addresses, offsets });
        }
    }
    found
}

fn rewrite(source: &[char], chosen: &[&Cand], with_offsets: bool) -> Text {
    let mut edits: Vec<Edit> = vec![];
    for c in chosen {
        let ext = c.head.windows(6).position(|w| w == ['e', 'x', 't', 'e', 'r', 'n']).unwrap();
        let mut t = c.head[..ext].to_vec();
        t.extend(cs(&format!("extern void {}(void);", st(&c.name))));
        edits.push((c.start, c.end, t));
        if with_offsets {
            edits.extend(c.offsets.iter().map(|&(amp, _)| (amp, amp, cs("((s8 *)"))));
            edits.extend(c.offsets.iter().map(|&(_, stop)| (stop, stop, cs(")"))));
        }
    }
    edits.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)));
    splice(source.to_vec(), &edits)
}

pub fn variants(source: &[char], name: &[char], header: &[char], callees: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut context = blank(header);
    context.push('\n');
    context.extend(callees);
    context.push('\n');
    context.extend(&part.clean);
    let found: Vec<Cand> = candidates(source, &context)
        .into_iter()
        .filter(|c| c.addresses.iter().any(|&at| part.opening < at && at < part.end))
        .collect();
    if found.is_empty() {
        return vec![];
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for with_offsets in [false, true] {
        let family = if with_offsets { "code_symbol_byte_offset" } else { "code_symbol_function" };
        if with_offsets && !found.iter().any(|c| !c.offsets.is_empty()) {
            continue;
        }
        let mut groups: Vec<Vec<&Cand>> = found.iter().take(LIMIT).map(|c| vec![c]).collect();
        if found.len() > 1 {
            groups.push(found.iter().collect());
        }
        for g in groups {
            if with_offsets && !g.iter().any(|c| !c.offsets.is_empty()) {
                continue;
            }
            let text = rewrite(source, &g, with_offsets);
            if text != source && !out.iter().any(|(f, t)| *f == cs(family) && *t == text) {
                out.push((cs(family), text));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "code_symbol_declaration.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
