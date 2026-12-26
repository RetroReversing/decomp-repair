//! default_neighbour_case.py: a `switch` whose `default:` arm also answers the value just below its lowest case, written
//! with that case label (`case m-1:` right before `default:`). One child per switch, at most `LIMIT`.
//! Only the switch's own labels count, not those of a switch inside it, and negative ones do too. A switch GCC writes as
//! a tree of compares because its labels are too few for a jump table (`expand_end_case`: the range over ten times the
//! labels, a run of labels on one arm counting as two) and that one more label would make a table also gets a child with
//! the lowest free value between its labels on `default:`: the table's entry there is the default's either way (a
//! 1087-instruction N64 menu, KMC GCC 2.7.2, nine labels over 94 values: 8560 -> 0).
//! `None` from `variants`: Python raises or reads a number its own way (`int(text, 0)` of a decimal with a leading
//! zero, a non-ASCII digit, a value beyond `i128`): keep the Python.
use super::csource::{blank, find, rfind_char, strip};
use super::pattern_repairs::{close, finditer, group, py_int, re};

const FAMILY: &str = "default_neighbour_case";
const LIMIT: usize = 3;

type Text = Vec<char>;

/// `int(text, 0)` for the `0[xX]hex+` or `\d+` spellings the case pattern captures; `None` where Python raises or the
/// answer is not plain ASCII (Unicode digits) or beyond `i128`.
fn int0(t: &[char]) -> Option<i128> {
    if !t.iter().all(|c| c.is_ascii()) {
        return None;
    }
    if t.len() > 1 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return py_int(t, 16);
    }
    if t.len() > 1 && t[0] == '0' {
        return if t.iter().all(|&c| c == '0') { Some(0) } else { None };
    }
    py_int(t, 10)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let case = re(r"(?<![\w.])case\s+(-?)\s*(0[xX][0-9a-fA-F]+|\d+)\s*:");
    let default_ = re(r"(?<![\w.])default\s*:");
    let inner = re(r"\bswitch\s*\([^{};]*\)\s*\{");
    let mut out: Vec<Text> = vec![];
    for hit in finditer(&re(r"\bswitch\s*\([^{};]*\)\s*\{"), &clean, span.0, span.1) {
        let open_at = hit[1].unwrap() - 1;
        let Some(stop) = close(&clean, open_at, '{', '}') else { continue };
        let mut own: Text = clean[open_at + 1..(stop - 1).max(open_at + 1)].to_vec();
        while let Some(m) = inner.search(&own, 0) {
            let end = close(&own, m[1].unwrap() - 1, '{', '}').unwrap_or(own.len());
            own[m[0].unwrap()..end].iter_mut().for_each(|c| if *c != '\n' { *c = ' ' });
        }
        let block = &own[..];
        let mut values: Vec<i128> = vec![];
        // the labels as GCC counts them: one, or two for a run of values on one arm
        let (mut nodes, mut last): (i128, Option<(i128, usize, bool)>) = (0, None);
        for m in case.find_all(block) {
            let sign = if group(block, &m, 1).is_empty() { 1 } else { -1 };
            let value = sign * int0(group(block, &m, 2))?;
            values.push(value);
            let run = matches!(last, Some((v, end, _)) if value == v + 1 && strip(&block[end..m[0].unwrap()]).is_empty());
            let counted = run && matches!(last, Some((_, _, true)));
            nodes += i128::from(!counted);
            last = Some((value, m[1].unwrap(), run));
        }
        let Some(default) = default_.search(block, 0) else { continue };
        if values.len() < 2 {
            continue;
        }
        let (low, high) = (*values.iter().min().unwrap(), *values.iter().max().unwrap());
        let mut added: Vec<i128> = vec![];
        if low >= 1 {
            added.push(low - 1);
        }
        let short = |count: i128, range: i128| count < 5 || range > 10 * count;
        // the label below the lowest may make the table already
        let below = low >= 1 && !short(nodes + 1, high - low + 1);
        if short(nodes, high - low) && !short(nodes + 1, high - low) && !below {
            added.extend((low..high).find(|v| !values.contains(v)));
        }
        let at = open_at + 1 + default[0].unwrap();
        let line_start = (rfind_char(source, '\n', at) + 1) as usize;
        let before = &source[line_start..at];
        let indent: Text = before.iter().take_while(|&&c| c == ' ' || c == '\t').cloned().collect();
        if !strip(before).is_empty() {
            continue;
        }
        for value in added {
            let mut text: Text = source[..at].to_vec();
            text.extend(format!("case {value}:\n").chars());
            text.extend_from_slice(&indent);
            text.extend_from_slice(&source[at..]);
            if !out.contains(&text) {
                out.push(text);
            }
        }
    }
    Some(out.into_iter().take(LIMIT).map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "default_neighbour_case.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| {
            list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))
        })),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::cs;
    use super::*;

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).unwrap().into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const MENU: &str = "void f(s32 a, s32 b) {\n    switch (a) {\n    case -2:\n        g();\n        break;\n    case 4: {\n        switch (b) {\n        default:\n        case 90:\n            h();\n        }\n        break;\n    }\n    case 20:\n    case 21:\n    case 22:\n        k();\n        break;\n    case 50:\n        m();\n        break;\n    default:\n        n();\n    }\n}\n";

    #[test]
    fn a_label_short_of_a_jump_table() {
        // -2, 4, 20..22 (two), 50: five for a range of 52; a sixth makes the table
        let out = all(MENU);
        assert_eq!(out.len(), 1, "{out:#?}");
        assert!(out[0].contains("    case -1:\n    default:\n        n();"), "{}", out[0]);
        // the table is there already
        assert!(all(&MENU.replace("case 50:", "case 40:")).is_empty());
        // one label would not do
        assert!(all(&MENU.replace("case 50:", "case 99:")).is_empty());
    }

    #[test]
    fn the_value_below_the_lowest_still_comes_first() {
        let out = all("void f(s32 a) {\n    switch (a) {\n    case 1:\n        g();\n        break;\n    case 2:\n        h();\n        break;\n    default:\n        n();\n    }\n}\n");
        assert!(out[0].contains("    case 0:\n    default:"), "{out:#?}");
    }
}
