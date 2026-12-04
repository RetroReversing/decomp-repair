//! exit_guard_assignment_sink.py: an assignment written above an early-return guard, moved below it.
//! Complete for every argument (no keep-Python domain).
use super::integer_repair_support::{address_taken, edit, view, View, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, re, re_m, rstrip, slice, slice_from, Edit};
use super::wave3_m_util::{grp, strip, sub};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "exit_guard_assignment_sink";
const LIMIT: usize = 12;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    st(&escape(t))
}

fn quiet(text: &[char]) -> bool {
    let cast = re(r"\(\s*(?:(?:const|struct|union|unsigned|signed)\s+)*[A-Za-z_]\w*[\s*]*\)");
    let plain = sub(&cast, &[' '], text, 0);
    let effect = re(r"(?<![=!<>])=(?!=)|<<=|>>=|\+\+|--");
    let call = re(&format!(r"(?<![\w.>])(?!(?:if|sizeof)\b){IDENT}\s*\(|\)\s*\(\s*(?![\s*]*\))[^()]*,|\]\s*\("));
    !(effect.search(&plain, 0).is_some() || call.search(&plain, 0).is_some() || re(r"\)\s*\(|\bvolatile\b").search(&plain, 0).is_some())
}

fn local(part: &View, name: &[char]) -> bool {
    let head = rstrip(slice(&part.clean, 0, part.opening));
    let parameters: Text = if head.last() == Some(&')') {
        let r = (0..head.len()).rev().find(|&k| head[k] == '(').map_or(-1isize, |k| k as isize);
        let lo = (r + 1) as usize;
        if lo < head.len() - 1 { head[lo..head.len() - 1].to_vec() } else { vec![] }
    } else {
        vec![]
    };
    let n = esc(name);
    let declared = re_m(&format!(
        r"(?:^|[;{{])[ \t]*(?!(?:return|else|goto)\b)((?:{IDENT}[ \t]+|{IDENT}[ \t]*\*+[ \t]*)+)(?:{IDENT}[ \t]*,[ \t]*\**[ \t]*)*{n}[ \t]*[;,=]"
    ))
    .search(part.body(), 0);
    if let Some(d) = declared {
        if re(r"\b(?:static|extern|volatile)\b").search(grp(part.body(), &d, 1).unwrap(), 0).is_some() {
            return false;
        }
    } else if re(&format!(r"[\w*]\s*[\s*]{n}\s*(?:,|$)")).search(&parameters, 0).is_none() || super::pattern_repairs::contains(&parameters, "volatile") {
        return false;
    }
    !address_taken(part.body(), name)
}

type Guard = (Text, Text, usize);

fn guard(clean: &[char], at: usize, end: usize) -> Option<Guard> {
    let cut = &clean[..end.min(clean.len())];
    let head = re(r"\s*if\s*\(").match_at(cut, at)?;
    let h1 = head[1].unwrap();
    let condition_end = close_paren(clean, h1 - 1).filter(|&e| e != 0)?;
    let braced = re(r"\s*\{").match_at(cut, condition_end);
    let (stop, body): (usize, Text);
    if let Some(b) = braced {
        let b1 = b[1].unwrap();
        stop = close(clean, b1 - 1, '{', '}').filter(|&e| e != 0)?;
        body = slice(clean, b1, stop.saturating_sub(1)).to_vec();
        if re(r"(?:^|[;}])\s*return\b[^;{}]*;\s*$").search(&body, 0).is_none() {
            return None;
        }
    } else {
        let single = re(r"\s*return\b[^;{}]*;").match_at(cut, condition_end)?;
        stop = single[1].unwrap();
        body = slice(clean, single[0].unwrap(), stop).to_vec();
    }
    if re(r"\s*else\b").match_at(slice(clean, stop, stop + 40), 0).is_some()
        || re(r"\b(?:break|continue|goto|case|default|volatile)\b|(?m:^\s*\w+\s*:(?!:))").search(&body, 0).is_some()
    {
        return None;
    }
    Some((slice(clean, h1 - 1, condition_end).to_vec(), body, stop))
}

fn guards(clean: &[char], mut at: usize, end: usize) -> Vec<Guard> {
    let mut found = vec![];
    while let Some(g) = guard(clean, at, end) {
        at = g.2;
        found.push(g);
    }
    found
}

fn crossable(gs: &[Guard], names: &str) -> usize {
    let pat = re(&format!(r"(?<![\w.>])(?:{names})\b"));
    let mut crossed = 0;
    for (condition, body, _) in gs {
        let mut both = condition.clone();
        both.extend_from_slice(body);
        if !quiet(condition) || pat.search(&both, 0).is_some() {
            break;
        }
        crossed += 1;
    }
    crossed
}

fn below(source: &[char], clean: &[char], mut stop: usize, lines: &[char], removals: &[Edit]) -> Text {
    let mut lines = lines.to_vec();
    if clean.get(stop) == Some(&'\n') {
        stop += 1;
    } else {
        lines.insert(0, '\n');
    }
    let mut all = removals.to_vec();
    all.push((stop, stop, lines));
    edit(source, &all)
}

fn counts(crossed: usize) -> Vec<usize> {
    if crossed == 0 { vec![] } else if crossed == 1 { vec![1] } else { vec![crossed, 1] }
}

fn rstrip_last(clean: &[char], upto: usize) -> Option<char> {
    rstrip(&clean[..upto]).last().copied()
}

fn initialisers(source: &[char], part: &View) -> Vec<(String, Text)> {
    let clean = &part.clean;
    let declare = re_m(&format!(
        r"^([ \t]*)(?!(?:return|else|goto)\b)((?:{IDENT}[ \t]+|{IDENT}[ \t]*\*+[ \t]*)+)({IDENT})[ \t]*=(?!=)([^;{{}}\n,]+);[ \t]*\n"
    ));
    let later_re = re(&format!(
        r"\s*(?!(?:return|else|goto)\b)(?:{IDENT}[ \t]+|{IDENT}[ \t]*\*+[ \t]*)+{IDENT}\s*(?:\[[^\]]*\]\s*)?(?:=([^;{{}},]+))?;"
    ));
    let mut result = vec![];
    for hit in finditer(&declare, clean, part.opening + 1, part.end) {
        let kind = grp(clean, &hit, 2).unwrap();
        let var = grp(clean, &hit, 3).unwrap().to_vec();
        let hs = hit[0].unwrap();
        if !matches!(rstrip_last(clean, hs), Some(';') | Some('{')) || re(r"\*[\s*]*const\b").search(kind, 0).is_some() {
            continue;
        }
        if re(r"\bconst\b").search(kind, 0).is_some() && !kind.contains(&'*') {
            continue;
        }
        if !quiet(grp(clean, &hit, 4).unwrap()) || !local(part, &var) {
            continue;
        }
        let mut at = hit[1].unwrap();
        let cut = &clean[..part.end.min(clean.len())];
        let var_re = re(&format!(r"(?<![\w.>]){}\b", esc(&var)));
        while let Some(later) = later_re.match_at(cut, at) {
            let whole = slice(clean, later[0].unwrap(), later[1].unwrap());
            let rhs: &[char] = grp(clean, &later, 1).unwrap_or(&[]);
            if var_re.search(whole, 0).is_some() || !quiet(rhs) {
                break;
            }
            at = later[1].unwrap();
        }
        let gs = guards(clean, at, part.end);
        let crossed = crossable(&gs, &esc(&var).replace("\\", "\\"));
        let (indent, rs, re_, ts, ve) = (grp(clean, &hit, 1).unwrap(), hit[8].unwrap(), hit[9].unwrap(), hit[4].unwrap(), hit[7].unwrap());
        for count in counts(crossed) {
            let mut line = indent.to_vec();
            line.extend_from_slice(&var);
            line.extend(cs(" ="));
            line.extend_from_slice(slice(source, rs, re_));
            line.extend(cs(";\n"));
            let mut declaration = indent.to_vec();
            declaration.extend_from_slice(slice(source, ts, ve));
            declaration.extend(cs(";\n"));
            result.push((FAMILY.to_string(), below(source, clean, gs[count - 1].2, &line, &[(hs, hit[1].unwrap(), declaration)])));
        }
    }
    result
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let assign = re_m(&format!(r"^[ \t]*({IDENT})[ \t]*=(?!=)([^;{{}}\n]+);[ \t]*\n"));
    let hits: Vec<Vec<Option<usize>>> = finditer(&assign, clean, part.opening + 1, part.end)
        .into_iter()
        .filter(|h| matches!(rstrip_last(clean, h[0].unwrap()), Some(';') | Some('{') | Some('}')))
        .collect();
    let mut result: Vec<(String, Text)> = vec![];
    for (index, last) in hits.iter().enumerate() {
        let gs = guards(clean, last[1].unwrap(), part.end);
        if gs.is_empty() {
            continue;
        }
        let mut run: Vec<&Vec<Option<usize>>> = vec![last];
        for earlier in hits[..index].iter().rev() {
            if !strip(slice(clean, earlier[1].unwrap(), run[0][0].unwrap())).is_empty() {
                break;
            }
            run.insert(0, earlier);
        }
        let options: Vec<Vec<&Vec<Option<usize>>>> = if run.len() > 1 { vec![vec![last], run.clone()] } else { vec![vec![last]] };
        for moved in options {
            if !moved.iter().all(|h| quiet(grp(clean, h, 2).unwrap()) && local(&part, grp(clean, h, 1).unwrap())) {
                continue;
            }
            let names: Vec<String> = moved.iter().map(|h| esc(grp(clean, h, 1).unwrap())).collect();
            let crossed = crossable(&gs, &names.join("|"));
            for count in counts(crossed) {
                let mut lines: Text = vec![];
                for h in &moved {
                    lines.extend_from_slice(slice(source, h[0].unwrap(), h[1].unwrap()));
                }
                result.push((
                    FAMILY.to_string(),
                    below(source, clean, gs[count - 1].2, &lines, &[(moved[0][0].unwrap(), moved.last().unwrap()[1].unwrap(), vec![])]),
                ));
            }
        }
    }
    result.extend(initialisers(source, &part));
    let mut uniq: Vec<(String, Text)> = vec![];
    for r in result {
        if !uniq.contains(&r) {
            uniq.push(r);
        }
    }
    uniq.truncate(LIMIT);
    let _ = slice_from;
    uniq
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "exit_guard_assignment_sink.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
