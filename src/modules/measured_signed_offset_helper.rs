//! measured_signed_offset_helper.py: outline repeated signed offsets when KMC's target computes the bias first.
//!
//! `None` (keep the Python): `normalized_integer_lines` hands over (a non-ASCII hexadecimal digit).
use super::csource::find;
use super::integer_repair_support::{edit, view, IDENT};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, contains, group, re, re_m, span};
use super::escape;

type Text = Vec<char>;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn chars(s: &str) -> Text {
    s.chars().collect()
}

fn join_lines(lines: &[Text]) -> Text {
    let mut out = vec![];
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.extend_from_slice(l);
    }
    out
}

/// `variants(source, name, header, rows)`; `rows` are `(marker, target, candidate)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(String, Text)>> {
    if !(45..=90).contains(&rows.len()) {
        return Some(vec![]);
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let rights: Vec<Text> = rows.iter().filter(|r| !r.2.is_empty()).map(|r| r.2.clone()).collect();
    let target = join_lines(&normalized_integer_lines(&lefts)?);
    let candidate = join_lines(&normalized_integer_lines(&rights)?);
    let target_re = re(&format!(
        r"sll \$a1, \$s2, 1\naddu \$a1, \$a1, \$s2\nsll \$a1, \$a1, 2\naddu \$a1, \$a1, \$s2\nlui \$v0, %hi\(({IDENT})\)\nlw \$v0, %lo\(\1\)\(\$v0\)\nsll \$a1, \$a1, 3\naddiu \$a1, \$a1, 396\njal ({IDENT})\naddu \$a1, \$v0, \$a1"
    ));
    let Some(witness) = target_re.search(&target, 0) else { return Some(vec![]) };
    if !contains(&candidate, "addiu $v0, $v0, 396") {
        return Some(vec![]);
    }
    let part = view(source, name);
    let span_ = find(source, name);
    let end = part.as_ref().and_then(|p| close(&p.clean, p.opening, '{', '}')).filter(|e| *e != 0);
    let (Some(mut part), Some(span_), Some(end)) = (part, span_, end) else { return Some(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__|__LINE__|__repair_offset_helper)\b").search(&part.clean, 0).is_some()
        || re(r"\b__repair_offset_helper\b").search(header, 0).is_some()
    {
        return Some(vec![]);
    }
    part.end = end;
    let (base, call) = (group(&target, &witness, 1).to_vec(), group(&target, &witness, 2).to_vec());
    let before = &part.clean[..part.opening];
    let n = esc(name);
    let Some(sig) = re(&format!(r"\bvoid\s+{n}\s*\(\s*s32\s+({IDENT})\s*,\s*s32\s+{IDENT}\s*\)\s*$")).search(before, 0) else {
        return Some(vec![]);
    };
    if re(&format!(r"\bextern\s+s32\s+{}\s*;", esc(&base))).search(before, 0).is_none() {
        return Some(vec![]);
    }
    let index = group(before, &sig, 1).to_vec();
    let ix = esc(&index);
    let body = part.body().to_vec();
    let mut all = source.to_vec();
    all.push('\n');
    all.extend_from_slice(header);
    if re(&format!(r"(?&)\s*{ix}\b|\b{ix}\s*(?:=(?!=)|\+\+|--|[+*/-]=)")).search(&body, 0).is_some()
        || re_m(&format!(r"^\s*#\s*(?:define|undef)\s+(?:{ix}|{})\b", esc(&base))).search(&all, 0).is_some()
    {
        return Some(vec![]);
    }
    let offset = re(&format!(r"\(\s*{ix}\s*\*\s*0x68\s*\)\s*\+\s*0x18[Cc]\b"));
    let matches = offset.find_all(&body);
    if matches.len() != 2 || re(&format!(r"\b{}\s*\(", esc(&call))).find_all(&body).len() < 2 {
        return Some(vec![]);
    }
    let start = part.opening + 1;
    for hit in &matches {
        let (h0, h1) = span(hit, 0);
        let lo = (start + h0).min(source.len());
        let hi = (start + h1).min(source.len()).max(lo);
        if source[lo..hi] != body[h0..h1] {
            return Some(vec![]);
        }
    }
    let helper = chars("static inline int __repair_offset_helper(s32 value)\n{ return (value * 0x68) + 0x18C; }\n\n");
    let mut edits = vec![(span_.0, span_.0, helper)];
    for hit in &matches {
        let (h0, h1) = span(hit, 0);
        let mut rep = chars("__repair_offset_helper(");
        rep.extend_from_slice(&index);
        rep.push(')');
        edits.push((start + h0, start + h1, rep));
    }
    Some(vec![("measured_signed_offset_helper".to_string(), edit(source, &edits))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_signed_offset_helper.variants" => {
            let rows: Vec<(Text, Text, Text)> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
