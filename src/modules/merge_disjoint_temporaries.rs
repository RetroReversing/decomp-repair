//! merge_disjoint_temporaries.py: m2c's `temp_s0`, `temp_s0_2`, ... (one value each, one after another) written as one variable.
//! A register's `temp_`, `var_` and home slot (`sp40 = temp_v0;`) are also joined together, all in one child (register_runs).
//! `dispatch` answers `ni` for a `None`/non-string argument and where the Python's `clean[position]` raises `IndexError`.
use super::c_scan::close;
use super::integer_repair_support::{address_taken, edit, view, View};
use super::pattern_repairs::{finditer, group, lstrip, rstrip, slice, slice_from, span};
use super::{cs, escape};
use super::pattern_repairs::{re, re_m};
use super::csource::strip;

type Text = Vec<char>;
const FAMILY: &str = "merge_disjoint_temporaries";
const LIMIT: usize = 10;

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn cl(clean: &[char], at: usize, l: char, r: char) -> isize {
    close(clean, at as isize, &[l], &[r]).unwrap_or(-1)
}

fn mentions(clean: &[char], name: &[char], lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let t = slice(clean, lo, hi);
    re(&format!(r"(?<![\w.>]){}\b", esc(name))).find_all(t).iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect()
}

/// `_loops(clean, lo, hi)`. Outer `None`: Python raises; inner `None`: a loop this does not read.
fn loops(clean: &[char], lo: usize, hi: usize) -> Option<Option<Vec<(usize, usize)>>> {
    let (mut spans, mut tails): (Vec<(usize, usize)>, Vec<usize>) = (vec![], vec![]);
    let region = slice(clean, lo, hi);
    let tail_re = re(r"\s*while\s*\((?P<cond>[^;]*)\)\s*;");
    for hit in re(r"\bdo\b\s*\{").find_all(region) {
        let opening = lo + hit[1].unwrap() - 1;
        let end = cl(clean, opening, '{', '}');
        let tail = if end >= 0 { tail_re.match_at(slice(clean, end as usize + 1, hi), 0) } else { None };
        let Some(tail) = tail else { return Some(None) };
        let end = end as usize;
        let rest = slice_from(clean, end + 1);
        let w = (0..rest.len()).find(|&i| rest[i..].starts_with(&cs("while"))).unwrap_or(0);
        // Python's `.index('while')` raises when absent, but the matched tail contains one.
        tails.push(end + 1 + w);
        let rel = slice(clean, end + 1, hi);
        if strip(group(rel, &tail, 1)) != ['0'] {
            spans.push((lo + hit[0].unwrap(), end + 1 + tail[1].unwrap()));
        }
    }
    for hit in re(r"\b(?:for|while)\s*\(").find_all(region) {
        let start = lo + hit[0].unwrap();
        if tails.contains(&start) {
            continue;
        }
        let after = cl(clean, lo + hit[1].unwrap() - 1, '(', ')');
        if after < 0 {
            return Some(None);
        }
        let rest = slice(clean, after as usize + 1, hi);
        let position = hi - lstrip(rest).len();
        let Some(&c) = clean.get(position) else { return None };
        let end = if c == '{' {
            cl(clean, position, '{', '}')
        } else {
            clean[position..].iter().position(|&x| x == ';').map_or(-1, |p| (position + p) as isize)
        };
        if end < 0 {
            return Some(None);
        }
        spans.push((start, end as usize + 1));
    }
    for hit in re(r"\bgoto\s+(\w+)\s*;").find_all(region) {
        let label = re(&format!(r"(?<![\w?]){}\s*:(?!:)", esc(group(region, &hit, 1)))).search(region, 0);
        if let Some(label) = label {
            if label[0].unwrap() < hit[0].unwrap() {
                spans.push((lo + label[0].unwrap(), lo + hit[1].unwrap()));
            }
        }
    }
    Some(Some(spans))
}

fn whole(text: &[char], opening: usize) -> bool {
    opening < text.len() && text[opening] == '(' && cl(text, opening, '(', ')') == text.len() as isize - 1
}

fn signed_read(value: &[char], kind: &str) -> bool {
    let value = strip(value);
    if let Some(f) = re(r"M2C_FIELD\s*(?=\()").match_at(value, 0) {
        return whole(value, f[1].unwrap()) && re(&format!(r",\s*{kind}\s*\*\s*,[^,]*\)$")).search(value, 0).is_some();
    }
    let Some(cast) = re(&format!(r"(?:\*\s*\(\s*{kind}\s*\*\s*\)|\(\s*{kind}\s*\))\s*")).match_at(value, 0) else { return false };
    let rest = slice_from(value, cast[1].unwrap());
    re(r"[A-Za-z_]\w*\Z").match_at(rest, 0).is_some() || whole(rest, 0)
}

fn widens(clean: &[char], kind: &str, spots: &[(usize, usize)]) -> bool {
    let after_re = re(r"(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)=)");
    let before_re = re(r"(?:\+\+|--)\s*$");
    let write_re = re(r"=(?!=)\s*([^;{}]*);");
    for &(_, end) in spots {
        let after = lstrip(slice_from(clean, end));
        if after_re.match_at(after, 0).is_some() || before_re.search(rstrip(slice(clean, 0, end)), 0).is_some() {
            return false;
        }
        if let Some(w) = write_re.match_at(after, 0) {
            if !signed_read(group(after, &w, 1), kind) {
                return false;
            }
        }
    }
    true
}

#[derive(Clone)]
struct Member {
    name: Text,
    first: usize,
    last: usize,
    spots: Vec<(usize, usize)>,
    decl: (usize, usize),
}
type Run = Vec<Member>;

fn name_base(name: &[char]) -> Option<Text> {
    let m = re(r"(?P<base>(?:temp|var)_\w*?)(?:_(?P<n>\d+))?\Z").match_at(name, 0)?;
    Some(group(name, &m, 1).to_vec())
}

fn passed_on(clean: &[char], previous: &Member, member: &Member) -> bool {
    let Some(p) = clean[member.first.min(clean.len())..].iter().position(|&c| c == ';') else { return false };
    let end = member.first + p;
    if re(r"[{}?]").search(slice(clean, member.first, end), 0).is_some() {
        return false;
    }
    for &(start, stop) in &previous.spots {
        if stop <= member.first {
            continue;
        }
        if !(member.first < start && stop <= end) {
            return false;
        }
        if re(r"(?:\+\+|--|(?&))\s*$").search(slice(clean, 0, start), 0).is_some()
            || re(r"\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))").match_at(slice(clean, stop, end + 1), 0).is_some()
        {
            return false;
        }
    }
    true
}

/// `_runs(part)`, and the runs of `register_runs`. `None`: Python raises.
fn runs(part: &View) -> Option<(Vec<Run>, Vec<Run>)> {
    let (clean, lo, hi) = (&part.clean, part.opening, part.end);
    let Some(spans_of_loops) = loops(clean, lo, hi)? else { return Some((vec![], vec![])) };
    let decl_re = re_m(r"^[ \t]*(?P<type>[A-Za-z_][\w \t]*\**)[ \t]*(?P<name>(?:temp|var)_\w+)[ \t]*;[ \t]*\n?");
    let mut declared: Vec<(Text, Vec<((usize, usize), Text)>)> = vec![];
    for hit in finditer(&decl_re, clean, lo, hi) {
        let kind: Text = group(clean, &hit, 1).iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect();
        let nm = group(clean, &hit, 2).to_vec();
        let h = (hit[0].unwrap(), hit[1].unwrap());
        match declared.iter_mut().find(|(n, _)| *n == nm) {
            Some(slot) => slot.1.push((h, kind)),
            None => declared.push((nm, vec![(h, kind)])),
        }
    }
    let wide = |k: &str| match k { "s16" | "s8" => Some("s32"), _ => None };
    let mut groups: Vec<((Text, String), Vec<Member>)> = vec![];
    let mut narrow: Vec<Text> = vec![];
    let wide_bases: Vec<Text> = declared
        .iter()
        .filter(|(_, f)| f.len() == 1 && st(&f[0].1) == "s32")
        .filter_map(|(n, _)| name_base(n))
        .collect();
    for (nm, found) in &declared {
        let Some(base) = name_base(nm) else { continue };
        if found.len() != 1 {
            continue;
        }
        let (h, kind) = (&found[0].0, st(&found[0].1));
        let spots: Vec<(usize, usize)> =
            mentions(clean, nm, lo, hi).into_iter().map(|(a, b)| (lo + a, lo + b)).filter(|&(a, _)| !(h.0 <= a && a < h.1)).collect();
        if spots.is_empty() || address_taken(slice(clean, lo, hi), nm) {
            continue;
        }
        let first = spots[0];
        let before = rstrip(slice(clean, 0, first.0));
        let ok_before = before.is_empty()
            || matches!(before.last(), Some(';' | '{' | '}'))
            || before.ends_with(&cs("else"))
            || before.ends_with(&cs("do"));
        if re(r"=(?!=)").match_at(lstrip(slice_from(clean, first.1)), 0).is_none() || !ok_before {
            continue;
        }
        let mut kind = kind;
        if let Some(w) = wide(&kind) {
            if wide_bases.contains(&base) && widens(clean, &kind, &spots) {
                narrow.push(nm.clone());
                kind = w.to_string();
            }
        }
        let member = Member { name: nm.clone(), first: first.0, last: spots[spots.len() - 1].1, spots, decl: *h };
        match groups.iter_mut().find(|(k, _)| k.0 == base && k.1 == kind) {
            Some(slot) => slot.1.push(member),
            None => groups.push(((base, kind), vec![member])),
        }
    }
    let roles = register_runs(part, &groups, &declared, &spans_of_loops);
    let mut out: Vec<Run> = vec![];
    for (_, mut members) in groups {
        members.sort_by_key(|m| m.first);
        let mut run: Run = vec![];
        for member in members {
            if let Some(previous) = run.last() {
                let together = spans_of_loops.iter().any(|&(a, b)| {
                    previous.spots.iter().any(|&(x, _)| a <= x && x < b) && member.spots.iter().any(|&(x, _)| a <= x && x < b)
                });
                if (previous.last <= member.first || passed_on(clean, previous, &member)) && !together {
                    run.push(member);
                    continue;
                }
                if run.len() > 1 {
                    out.push(run.clone());
                }
            }
            run = if narrow.contains(&member.name) { vec![] } else { vec![member] };
        }
        if run.len() > 1 {
            out.push(run);
        }
    }
    out.sort_by_key(|r| r[0].first);
    Some((out, roles))
}

type Declared = Vec<(Text, Vec<((usize, usize), Text)>)>;

/// One run per target register that has more than `runs` finds: `temp_R` and `var_R` alike, and the frame slot that is the
/// register's home (`sp40`, set by `sp40 = temp_v0;`), which m2c shows as a local of its own where the register was
/// needed for something else meanwhile. Where members overlap, those that end first stay, so the run is as long as it
/// can be: a grouping that leaves one of the roles out is often worse than none, so it is offered whole.
fn register_runs(part: &View, groups: &[((Text, String), Vec<Member>)], declared: &Declared, spans_of_loops: &[(usize, usize)]) -> Vec<Run> {
    let (clean, lo, hi) = (&part.clean, part.opening, part.end);
    let mut by: Vec<((Text, String), Vec<Member>, usize)> = vec![];
    for ((base, kind), members) in groups {
        let register: Text = base.iter().copied().skip_while(|&c| c != '_').skip(1).collect();
        let key = (register, kind.clone());
        match by.iter_mut().find(|(k, _, _)| *k == key) {
            Some(slot) => {
                slot.1.extend(members.iter().cloned());
                slot.2 += 1;
            }
            None => by.push((key, members.clone(), 1)),
        }
    }
    let home_decl = re_m(r"^[ \t]*(?P<type>[A-Za-z_][\w \t]*?)[ \t]+(?P<name>sp[0-9A-F]+)[ \t]*;[ \t]*\n?");
    let copy = re(r"(?<![\w.>])(?P<to>sp[0-9A-F]+)\s*=\s*(?P<from>(?:temp|var)_\w+)\s*;");
    for hit in finditer(&home_decl, clean, lo, hi) {
        let (kind, home) = (st(strip(group(clean, &hit, 1))), group(clean, &hit, 2).to_vec());
        let decl = (hit[0].unwrap(), hit[1].unwrap());
        let copies: Vec<Text> =
            finditer(&copy, clean, lo, hi).iter().filter(|c| group(clean, c, 1) == home).map(|c| group(clean, c, 2).to_vec()).collect();
        let Some(slot) = by.iter_mut().find(|(k, members, _)| k.1 == kind && members.iter().any(|m| copies.contains(&m.name))) else { continue };
        if declared.iter().any(|(n, _)| *n == home) || address_taken(slice(clean, lo, hi), &home) {
            continue;
        }
        let spots: Vec<(usize, usize)> = mentions(clean, &home, lo, hi)
            .into_iter()
            .map(|(a, b)| (lo + a, lo + b))
            .filter(|&(a, _)| !(decl.0 <= a && a < decl.1))
            .collect();
        let Some(&first) = spots.first() else { continue };
        if re(r"=(?!=)").match_at(lstrip(slice_from(clean, first.1)), 0).is_none() {
            continue;
        }
        slot.1.push(Member { name: home, first: first.0, last: spots[spots.len() - 1].1, spots, decl });
        slot.2 += 1;
    }
    let mut out = vec![];
    for (_, mut members, kinds) in by {
        if kinds < 2 {
            continue; // (one name's own run is `runs`')
        }
        members.sort_by_key(|m| (m.last, m.first));
        let mut run: Run = vec![];
        for member in members {
            let fits = run.last().is_none_or(|previous| {
                (previous.last <= member.first || passed_on(clean, previous, &member))
                    && !spans_of_loops.iter().any(|&(a, b)| {
                        previous.spots.iter().any(|&(x, _)| a <= x && x < b) && member.spots.iter().any(|&(x, _)| a <= x && x < b)
                    })
            });
            if fits {
                run.push(member);
            }
        }
        if run.len() > 2 {
            out.push(run);
        }
    }
    out
}

/// `keep = keep;`, what is left of a register's copy to its home once both are one local.
fn without_self_copies(text: &[char], kept: &[Text]) -> Text {
    let mut edits = vec![];
    for keep in kept {
        let one = esc(keep);
        for hit in re_m(&format!(r"^[ \t]*{one} = {one};[ \t]*\n")).find_all(text) {
            edits.push((hit[0].unwrap(), hit[1].unwrap(), vec![]));
        }
    }
    if edits.is_empty() { text.to_vec() } else { edit(text, &edits) }
}

fn merged(source: &[char], chosen: &[Run]) -> Text {
    let mut edits = vec![];
    for members in chosen {
        let keep = &members[0].name;
        for m in &members[1..] {
            for &(a, b) in &m.spots {
                edits.push((a, b, keep.clone()));
            }
            edits.push((m.decl.0, m.decl.1, vec![]));
        }
    }
    if edits.is_empty() { source.to_vec() } else { edit(source, &edits) }
}

/// `_unfenced(text, name, kept)`. `None`: Python raises.
fn unfenced(text: &[char], name: &[char], kept: &[Text]) -> Option<Text> {
    let fence = re(r"do\s*\{\s*(?P<stmt>[^;{}]*;)\s*\}\s*while\s*\(\s*0\s*\)\s*;");
    let flow = re(r"\b(?:break|continue|goto|return)\b");
    let mut text = text.to_vec();
    for _ in 0..8 {
        let Some(part) = view(&text, name) else { return Some(text) };
        let mut changed = false;
        for hit in finditer(&fence, &part.clean, part.opening, part.end) {
            let (s0, s1) = span(&hit, 1);
            let statement = &part.clean[s0..s1];
            if flow.search(statement, 0).is_some()
                || !kept.iter().any(|one| re(&format!(r"(?<![\w.>]){}\b", esc(one))).search(statement, 0).is_some())
            {
                continue;
            }
            let mut next = text[..hit[0].unwrap()].to_vec();
            next.extend_from_slice(&text[s0..s1]);
            next.extend_from_slice(&text[hit[1].unwrap()..]);
            text = next;
            changed = true;
            break;
        }
        if !changed {
            return Some(text);
        }
    }
    Some(text)
}

/// `variants(source, name)`. `None`: Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let (all, roles) = runs(&part)?;
    if all.is_empty() && roles.is_empty() {
        return Some(vec![]);
    }
    let mut plans: Vec<Vec<Run>> = all.iter().map(|r| vec![r.clone()]).collect();
    let mut files: Vec<(Text, Vec<Run>)> = vec![];
    for run in &all {
        let base = name_base(&run[0].name).unwrap_or_default();
        let key: Text = {
            let mut k = base.clone();
            while k.last().is_some_and(|c| c.is_ascii_digit()) {
                k.pop();
            }
            k
        };
        match files.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1.push(run.clone()),
            None => files.push((key, vec![run.clone()])),
        }
    }
    for (_, group) in &files {
        if 1 < group.len() && group.len() < all.len() {
            plans.push(group.clone());
        }
    }
    if all.len() > 1 {
        plans.push(all.clone());
    }
    for run in &all {
        if run.len() > 2 {
            for i in 0..run.len() - 1 {
                plans.push(vec![run[i..i + 2].to_vec()]);
            }
        }
    }
    let mut grouped: Vec<Vec<Run>> = roles.iter().map(|r| vec![r.clone()]).collect();
    if roles.len() > 1 {
        grouped.push(roles);
    }
    let mut out: Vec<Text> = vec![];
    for plan in grouped.iter().chain(&plans) {
        let kept: Vec<Text> = plan.iter().map(|members| members[0].name.clone()).collect();
        let m = without_self_copies(&merged(source, plan), &kept);
        let unf = unfenced(&m, name, &kept)?;
        out.push(m);
        out.push(unf);
    }
    let mut seen: Vec<Text> = vec![];
    for t in out {
        if t != source && !seen.contains(&t) {
            seen.push(t);
        }
    }
    seen.truncate(LIMIT);
    Some(seen.into_iter().map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use super::wave13a_args::{is_ffi, str_arg};
    match name {
        "merge_disjoint_temporaries.variants" => {
            let ffi = is_ffi(a);
            if a.len() != 2 {
                return Some("ni".into());
            }
            let (Some(source), Some(fname)) = (str_arg(a[0], ffi), str_arg(a[1], ffi)) else { return Some("ni".into()) };
            Some(match variants(&source, &fname) {
                None => "ni".into(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIAL: &str = "void f(s32 a) {\n    s32 sp40;\n    s32 temp_v0;\n    s32 var_v0;\n    s32 var_v0_2;\n    s32 var_v0_3;\n\n    if (a != 0) {\n        temp_v0 = angle(a) + 0x10;\n        show(temp_v0);\n        sp40 = temp_v0;\n        mark();\n    } else {\n        sp40 = 0;\n    }\n    draw(sp40);\n    var_v0 = a - 2;\n    if (var_v0 > 9) {\n        var_v0 -= 8;\n    }\n    draw(var_v0);\n    var_v0_2 = flags();\n    if (var_v0_2 & 1) {\n        var_v0_3 = a - 4;\n        draw(var_v0_3);\n        var_v0_2 = flags();\n    }\n    draw(var_v0_2);\n}\n";

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).unwrap().into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn a_registers_roles_and_its_home_are_one_local_in_one_child() {
        let first = &children(DIAL)[0];
        assert!(first.contains("temp_v0 = angle(a) + 0x10;") && !first.contains("temp_v0 = temp_v0;"), "{first}");
        assert!(first.contains("temp_v0 = 0;") && first.contains("draw(temp_v0);") && !first.contains("sp40"), "{first}");
        // of two that overlap the one that ends first stays, so the run is the longest
        assert!(first.contains("temp_v0 -= 8;") && first.contains("temp_v0 = a - 4;"), "{first}");
        assert!(first.contains("var_v0_2 = flags();") && !first.contains("s32 var_v0;") && !first.contains("var_v0_3"), "{first}");
    }

    #[test]
    fn a_home_read_beside_its_register_stays_its_own_local() {
        let beside = DIAL.replace("        mark();\n", "        draw(temp_v0);\n");
        assert!(children(&beside).iter().all(|child| child.contains("s32 sp40;") || child.contains("s32 temp_v0;")));
        let passed = DIAL.replace("draw(sp40);", "fill(&sp40);");
        assert!(children(&passed).iter().all(|child| child.contains("s32 sp40;")));
    }
}
