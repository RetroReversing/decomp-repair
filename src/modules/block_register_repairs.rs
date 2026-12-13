//! block_register_repairs.py: three source shapes that decide which registers a function's loops get.
//! `variants(source, name)` answers `Err(())` where the Python raises (`int(x, 0)` of a decimal with a leading zero in
//! `do_while_to_for`, a `do` with no `{` after it).
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, finditer, re, re_m, rstrip};
use super::wave3_m_util::{fullmatch, int0};
use super::{cs, escape};

type Text = Vec<char>;
type R<T> = Result<T, ()>;
type Caps = Vec<Option<usize>>;
type Edit = (usize, usize, Text);
const SYMBOL: &str = "symbol_pointer_inline";
const SPLIT: &str = "block_temp_split";
const FOR: &str = "do_while_to_for";
const NONZERO: &str = "inline_nonzero_test";
const IDENT: &str = r"[A-Za-z_]\w*";
const LIMIT: usize = 4;
const SPLIT_LIMIT: usize = 16;
const HELPER: &str = "repair_nonzero";

fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn g<'a>(t: &'a [char], m: &[Option<usize>], k: usize) -> &'a [char] {
    &t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]
}
fn gs(m: &[Option<usize>], k: usize) -> (usize, usize) {
    (m[2 * k].unwrap(), m[2 * k + 1].unwrap())
}
fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn find_from(t: &[char], ch: char, from: usize, to: usize) -> Option<usize> {
    (from..to.min(t.len())).find(|&i| t[i] == ch)
}
fn rfind_nl(t: &[char], lo: usize, hi: usize) -> Option<usize> {
    (lo..hi.min(t.len())).rev().find(|&i| t[i] == '\n')
}
fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn uniq<T: PartialEq + Clone>(v: Vec<T>) -> Vec<T> {
    let mut out: Vec<T> = vec![];
    for x in v {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    out
}

fn body_of(source: &[char], name: &[char]) -> Option<(Text, usize, usize)> {
    let span = find(source, name)?;
    let clean = blank(source);
    if re(r"\b(?:volatile\s+\w+\s*\*\s*)?(?:asm|__asm__)\b").search(sl(&clean, span.0, span.1), 0).is_some() {
        return None;
    }
    let opening = find_from(&clean, '{', span.0, span.1)?;
    let end = close(&clean, opening, '{', '}')?;
    Some((clean, opening, end))
}

fn apply(source: &[char], edits: &[Edit]) -> Text {
    let mut e = edits.to_vec();
    e.sort();
    e.reverse();
    let mut s = source.to_vec();
    for (start, stop, text) in e {
        s = cat(&[sl(&s, 0, start), &text, sl(&s, stop, s.len())]);
    }
    s
}

fn mentions(clean: &[char], name: &[char], start: usize, end: usize) -> Vec<Caps> {
    re(&format!(r"(?<![\w.>]){}\b", esc(name))).find_all(sl(clean, start, end))
}

fn symbol_pointers(source: &[char], name: &[char]) -> Vec<Text> {
    let Some((clean, opening, end)) = body_of(source, name) else { return vec![] };
    let body = sl(&clean, opening, end);
    let locals: Vec<Text> = re_m(&format!(r"^[ \t]*(?:[\w]+[ \t]+)+\**[ \t]*({IDENT})[ \t]*(?:=[^;]*)?;")).find_all(body).iter().map(|m| g(body, m, 1).to_vec()).collect();
    let initialised = re_m(&format!(r"^([ \t]*)(?:(?:const|unsigned|signed|struct)\s+)*{IDENT}\s*\*\s*({IDENT})\s*=\s*&\s*({IDENT})\s*;[ \t]*\n"));
    let declared = re_m(&format!(r"^[ \t]*(?:(?:const|unsigned|signed|struct)\s+)*{IDENT}\s*\*\s*({IDENT})\s*;[ \t]*\n"));
    let assigned = re_m(&format!(r"^[ \t]*({IDENT})\s*=(?!=)\s*&\s*({IDENT})\s*;[ \t]*\n"));
    type Found = (Text, Text, Vec<(usize, usize)>);
    let mut found: Vec<Found> = vec![];
    for hit in initialised.find_all(body) {
        found.push((g(body, &hit, 2).to_vec(), g(body, &hit, 3).to_vec(), vec![(hit[0].unwrap(), hit[1].unwrap())]));
    }
    let assigns = assigned.find_all(body);
    for decl in declared.find_all(body) {
        let sets: Vec<&Caps> = assigns.iter().filter(|m| g(body, m, 1) == g(body, &decl, 1)).collect();
        if sets.len() == 1 {
            found.push((g(body, &decl, 1).to_vec(), g(body, sets[0], 2).to_vec(), vec![(decl[0].unwrap(), decl[1].unwrap()), (sets[0][0].unwrap(), sets[0][1].unwrap())]));
        }
    }
    let mut chosen: Vec<(Text, Vec<(usize, usize)>, Vec<Caps>)> = vec![];
    let after_re = re(r"\s*(?:[-+*/|&^]?=(?!=)|\+\+|--)");
    let idx_re = re(r"\s*\[");
    for (pointer, symbol, spans) in &found {
        if locals.contains(symbol) || pointer == symbol {
            continue;
        }
        let reads: Vec<Caps> = mentions(&clean, pointer, opening, end)
            .into_iter()
            .filter(|m| !spans.iter().any(|&(a, b)| a <= m[0].unwrap() && m[0].unwrap() < b))
            .collect();
        let address = reads.iter().any(|m| {
            let p = opening + m[0].unwrap();
            clean.get(p.wrapping_sub(1)) == Some(&'&') && idx_re.match_at(sl(&clean, opening + m[1].unwrap(), clean.len()), 0).is_none()
        });
        if reads.is_empty() || address || reads.iter().any(|m| after_re.match_at(sl(&clean, opening + m[1].unwrap(), clean.len()), 0).is_some()) {
            continue;
        }
        chosen.push((symbol.clone(), spans.clone(), reads));
    }
    if chosen.is_empty() {
        return vec![];
    }
    let rewrite = |items: &[&(Text, Vec<(usize, usize)>, Vec<Caps>)]| -> Text {
        let mut edits: Vec<Edit> = vec![];
        for (symbol, spans, reads) in items.iter().map(|i| &**i) {
            edits.extend(spans.iter().map(|&(a, b)| (opening + a, opening + b, vec![])));
            edits.extend(reads.iter().map(|m| (opening + m[0].unwrap(), opening + m[1].unwrap(), cat(&[&cs("(&"), symbol, &cs(")")]))));
        }
        apply(source, &edits)
    };
    let mut result: Vec<Text> = vec![];
    if chosen.len() > 1 {
        result.push(rewrite(&chosen.iter().collect::<Vec<_>>()));
    }
    for item in &chosen {
        result.push(rewrite(&[item]));
    }
    let mut r = uniq(result);
    r.truncate(LIMIT);
    r
}

fn loops(clean: &[char], opening: usize, end: usize) -> R<Vec<(usize, usize)>> {
    let mut spans = vec![];
    for hit in re(r"\b(?:do|for|while)\b").find_all(sl(clean, opening, end)) {
        let at = opening + hit[0].unwrap();
        let word = st(g(sl(clean, opening, end), &hit, 0));
        if word == "do" {
            let brace = (at..clean.len()).find(|&i| clean[i] == '{');
            let stop_at = brace.unwrap_or(clean.len().saturating_sub(1));
            if full(r"do\s*", sl(clean, at, stop_at)).is_none() {
                continue;
            }
            let brace = brace.ok_or(())?;
            let body_end = close(clean, brace, '{', '}');
            let tail = body_end.and_then(|b| re(r"\s*while\s*\(").match_at(sl(clean, b, end), 0));
            let stop = match (body_end, tail) {
                (Some(b), Some(t)) => close(clean, b + t[1].unwrap() - 1, '(', ')'),
                _ => None,
            };
            if let Some(stop) = stop {
                spans.push((at, stop));
            }
        } else {
            let Some(paren) = (at..clean.len()).find(|&i| clean[i] == '(') else { continue };
            if !strip(sl(clean, at + word.chars().count(), paren)).is_empty() {
                continue;
            }
            let after = close(clean, paren, '(', ')');
            if let Some(after) = after {
                if re(r"\s*\{").match_at(sl(clean, after, end), 0).is_some() {
                    let Some(brace) = (after..clean.len()).find(|&i| clean[i] == '{') else { continue };
                    if let Some(stop) = close(clean, brace, '{', '}') {
                        spans.push((at, stop));
                    }
                }
            }
        }
    }
    spans.sort();
    spans.dedup();
    Ok(spans)
}

fn split_temporaries(source: &[char], name: &[char]) -> R<Vec<Text>> {
    let Some((clean, opening, end)) = body_of(source, name) else { return Ok(vec![]) };
    let lp = loops(&clean, opening, end)?;
    if lp.len() < 2 {
        return Ok(vec![]);
    }
    let top: Vec<(usize, usize)> = lp.iter().copied().filter(|s| !lp.iter().any(|o| o.0 <= s.0 && s.1 <= o.1 && o != s)).collect();
    let declaration = re_m(&format!(r"^([ \t]*)((?:(?:const|unsigned|signed|struct)\s+)*{IDENT}(?:\s*\*)*)\s*({IDENT})\s*;[ \t]*\n"));
    type Group = (Option<usize>, Vec<Caps>);
    let mut candidates: Vec<(Caps, Vec<Group>)> = vec![];
    let addr_rx = |var: &str| re(&format!(r"(?<![\w.])&\s*{var}\b"));
    for decl in finditer(&declaration, &clean, opening, end) {
        let var = g(&clean, &decl, 3).to_vec();
        let vs = st(&var);
        let (d0, d1) = (decl[0].unwrap(), decl[1].unwrap());
        let uses: Vec<Caps> = mentions(&clean, &var, opening, end).into_iter().filter(|m| !(d0 <= opening + m[0].unwrap() && opening + m[0].unwrap() < d1)).collect();
        if uses.len() < 3 || addr_rx(&esc(&var)).search(sl(&clean, opening, end), 0).is_some() {
            continue;
        }
        let mut groups: Vec<Group> = vec![];
        for m in uses {
            let at = opening + m[0].unwrap();
            let inside = top.iter().position(|s| s.0 <= at && at < s.1);
            match groups.iter_mut().find(|gr| gr.0 == inside) {
                Some(gr) => gr.1.push(m),
                None => groups.push((inside, vec![m])),
            }
        }
        if groups.iter().filter(|gr| gr.0.is_some()).count() < 2 {
            continue;
        }
        let mut ok = true;
        for (_, items) in &groups {
            let first = opening + items[0][0].unwrap();
            let line = rfind_nl(&clean, 0, first).map_or(0, |p| p + 1);
            let before = sl(&clean, line, first);
            let set = re(r"\s*=(?!=)").match_at(sl(&clean, opening + items[0][1].unwrap(), clean.len()), 0).is_some();
            if !(full(r"[ \t]*", before).is_some() || full(r"[ \t]*(?:\w+\s*=\s*[^;]*;\s*)?", before).is_some()) || !set {
                ok = false;
            } else if re(&format!(r"\b{}\b", esc(&var))).search(sl(&clean, first + var.len(), first + var.len() + 1), 0).is_some() {
                ok = false;
            }
        }
        let _ = vs;
        if ok {
            candidates.push((decl, groups));
        }
    }
    let mut result: Vec<Text> = vec![];
    for (decl, groups) in &candidates {
        let var = g(&clean, decl, 3).to_vec();
        let loops_with: Vec<usize> = groups.iter().filter_map(|gr| gr.0).collect();
        let name_of = |group: usize| -> Text {
            let index = loops_with.iter().position(|&x| x == group).unwrap();
            let mut n = var.clone();
            n.push('_');
            n.push(char::from_u32('b' as u32 + index as u32).unwrap_or('b'));
            n
        };
        let build = |selected: &[usize]| -> Text {
            let mut edits: Vec<Edit> = vec![];
            for &group in selected {
                let items = &groups.iter().find(|gr| gr.0 == Some(group)).unwrap().1;
                for m in items {
                    edits.push((opening + m[0].unwrap(), opening + m[1].unwrap(), name_of(group)));
                }
            }
            let mut added: Text = vec![];
            for &gp in selected {
                added.extend(cat(&[g(&clean, decl, 1), g(&clean, decl, 2), &cs(" "), &name_of(gp), &cs(";\n")]));
            }
            edits.push((decl[1].unwrap(), decl[1].unwrap(), added));
            apply(source, &edits)
        };
        if loops_with.len() > 2 {
            for gp in &loops_with[1..] {
                result.push(build(&[*gp]));
            }
        }
        result.push(build(&loops_with[1.min(loops_with.len())..]));
        if groups.iter().any(|gr| gr.0.is_none()) {
            result.push(build(&loops_with));
        }
    }
    let mut r = uniq(result);
    r.truncate(SPLIT_LIMIT);
    Ok(r)
}

#[allow(clippy::too_many_arguments)]
fn fixed_count(clean: &[char], opening: usize, end: usize, var: &str, init: &[char], condition: &[char], between: &[char], body: &[char]) -> R<bool> {
    let v = esc(&cs(var));
    let first = full(r"\s*(0x[\da-fA-F]+|\d+)[uU]?\s*", init);
    let bound = full(&format!(r"\s*{v}\s*<\s*(0x[\da-fA-F]+|\d+)[uU]?\s*"), condition);
    let (Some(first), Some(bound)) = (first, bound) else { return Ok(false) };
    let a = int0(g(init, &first, 1))?.ok_or(())?;
    let b = int0(g(condition, &bound, 1))?.ok_or(())?;
    if a >= b {
        return Ok(false);
    }
    if re(&format!(r"\b{v}\b|\b(?:goto|case|default|return|break|continue|if|else|for|while|do|switch)\b|[{{}}:]")).search(between, 0).is_some() {
        return Ok(false);
    }
    if re(&format!(r"(?:\+\+|--|(?&))\s*{v}\b|\b{v}\s*(?:\+\+|--|(?:<<|>>|[-+*/%&|^])?=(?!=))")).search(body, 0).is_some() {
        return Ok(false);
    }
    let region = sl(clean, opening, end);
    Ok(re_m(&format!(r"^[ \t]*(?:u32|s32|u16|s16|int|unsigned(?:\s+int)?)\s+{v}\s*;")).search(region, 0).is_some()
        && re(&format!(r"(?&)\s*{v}\b(?!\s*[\[.])")).search(region, 0).is_none())
}

fn for_loops(source: &[char], name: &[char]) -> R<Vec<Text>> {
    let Some((clean, opening, end)) = body_of(source, name) else { return Ok(vec![]) };
    let mut result: Vec<Text> = vec![];
    let step_re = re(&format!(r"(?:({IDENT})\s*(?:\+\+|\+=\s*1|=\s*\1\s*\+\s*1)|\+\+\s*({IDENT}))\s*;\s*$"));
    let nl = |t: &[char]| t.iter().filter(|&&c| c == '\n').count();
    for hit in re(r"\bdo\s*\{").find_all(sl(&clean, opening, end)) {
        let start = opening + hit[0].unwrap();
        let brace = opening + hit[1].unwrap() - 1;
        let body_end = close(&clean, brace, '{', '}');
        let tail = body_end.and_then(|b| re(r"\s*while\s*\(").match_at(sl(&clean, b, end), 0));
        let (Some(body_end), Some(tail)) = (body_end, tail) else { continue };
        let paren = body_end + tail[1].unwrap() - 1;
        let Some(stop) = close(&clean, paren, '(', ')') else { continue };
        if re(r"\s*;").match_at(sl(&clean, stop, end), 0).is_none() {
            continue;
        }
        let condition = strip(sl(source, paren + 1, stop - 1)).to_vec();
        let inner = sl(&clean, brace + 1, body_end - 1).to_vec();
        let Some(step) = step_re.search(&inner, 0) else { continue };
        let prefix = if step[4].is_some() { Some(g(&inner, &step, 2).to_vec()) } else { None };
        let var: Text = match &prefix {
            Some(p) => p.clone(),
            None => g(&inner, &step, 1).to_vec(),
        };
        let vs = st(&var);
        let v = esc(&var);
        let shifted = full(&format!(r"\(\s*{v}\s*\+\s*1\s*\)\s*<=\s*(\d+)([uU]?)"), &condition);
        let before = sl(&clean, opening, start);
        let immediate = re(&format!(r"(?<![\w.>]){v}\s*=\s*0\s*;\s*$")).search(before, 0);
        let body_without_step = &inner[..step[0].unwrap()];
        let limit: i128 = match &shifted {
            Some(s) => st(g(&condition, s, 1)).parse::<i128>().map_err(|_| ())?,
            None => 0,
        };
        let altered = re(&format!(r"(?:\+\+|--|(?&))\s*{v}\b|\b{v}\s*(?:\+\+|--|[+*/%&|^\-]?=(?!=))")).search(body_without_step, 0).is_some();
        let local = re(&format!(r"\b(?:u32|s32|unsigned\s+int|int)\s+{v}\s*;")).search(before, 0).is_some();
        let address_taken = re(&format!(r"(?&)\s*{v}\b")).search(sl(&clean, opening, end), 0).is_some();
        let semi_after = |stop: usize| -> R<usize> { Ok(stop + sl(&clean, stop, end).iter().position(|&c| c == ';').ok_or(())? + 1) };
        if let (Some(shifted), Some(immediate)) = (&shifted, &immediate) {
            if local && !address_taken && 0 < limit && limit <= 127 && !altered && re(r"\bcontinue\b").search(body_without_step, 0).is_none() {
                let init_start = opening + immediate[0].unwrap();
                let semicolon = semi_after(stop)?;
                let head = cs(&format!("for ({vs} = 0; {vs} < {}{}; ++{vs}) {{", st(g(&condition, shifted, 1)), st(g(&condition, shifted, 2))));
                result.push(apply(source, &[(init_start, brace + 1, head), (brace + 1 + step[0].unwrap(), semicolon, cs("}"))]));
                if result.len() >= LIMIT {
                    break;
                }
            }
        }
        if shifted.is_some() || prefix.is_some() {
            continue;
        }
        if re(r"\bcontinue\b").search(&inner, 0).is_some() || re(&format!(r"\b{vs}\b")).search(&condition, 0).is_none() {
            continue;
        }
        let init_re = re_m(&format!(r"^[ \t]*{vs}\s*=(?!=)\s*([^;]+);[ \t]*\n"));
        let Some(init) = init_re.find_all(before).into_iter().last() else { continue };
        let between = sl(before, init[1].unwrap(), before.len());
        let line_ok = re(r"\s*(?:\{|(?:volatile\s+|const\s+|unsigned\s+)*\w+\s*\*?\s*\w+(?:\s*=[^;]*)?;)?\s*");
        let any_bad = between.split(|&c| c == '\n').any(|line| fullmatch(&[&cs(r"\s*(?:\{|(?:volatile\s+|const\s+|unsigned\s+)*\w+\s*\*?\s*\w+(?:\s*=[^;]*)?;)?\s*")], 0, line).is_none());
        let _ = &line_ok;
        if any_bad && !fixed_count(&clean, opening, end, &vs, g(before, &init, 1), &condition, between, body_without_step)? {
            continue;
        }
        let init_text = strip(sl(source, opening + init[2].unwrap(), opening + init[3].unwrap())).to_vec();
        let line = rfind_nl(&clean, 0, start).map_or(0, |p| p + 1);
        let indent: Text = source[line..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let semicolon = semi_after(stop)?;
        let upto = brace + 1 + step[0].unwrap();
        let third = if nl(sl(&clean, brace, upto)) > 0 { rfind_nl(&clean, brace, upto).unwrap() } else { upto };
        let for_head = cat(&[&cs(&format!("for ({vs} = ")), &init_text, &cs("; "), &condition, &cs(&format!("; {vs}++) {{"))]);
        let tailtext = cat(&[&cs("\n"), &indent, &cs("}")]);
        let edits: Vec<Edit> = vec![(opening + init[0].unwrap(), opening + init[1].unwrap(), vec![]), (start, brace + 1, for_head), (third, semicolon, tailtext.clone())];
        result.push(apply(source, &edits));
        let kept: Vec<Edit> = vec![(start, brace + 1, cat(&[&cs("for (; "), &condition, &cs(&format!("; {vs}++) {{"))])), (third, semicolon, tailtext)];
        result.push(apply(source, &kept));
        if result.len() >= LIMIT {
            break;
        }
    }
    Ok(result)
}

fn nonzero_tests(source: &[char], name: &[char]) -> Vec<Text> {
    let Some((clean, opening, end)) = body_of(source, name) else { return vec![] };
    if re(&format!(r"\b{HELPER}\b")).search(source, 0).is_some() {
        return vec![];
    }
    let tests = re(&format!(r"\bif\s*\(\s*({IDENT})\s*!=\s*0\s*\)")).find_all(sl(&clean, opening, end));
    if tests.is_empty() {
        return vec![];
    }
    let span = find(source, name).unwrap();
    let line = rfind_nl(source, 0, span.0).map_or(0, |p| p + 1);
    let helper = cs(&format!("static inline int {HELPER}(int value) {{ return value != 0; }}\n"));
    let region = sl(&clean, opening, end);
    let build = |selected: &[&Caps]| -> Text {
        let mut edits: Vec<Edit> = selected.iter().map(|m| (opening + m[0].unwrap(), opening + m[1].unwrap(), cs(&format!("if ({HELPER}({}))", st(g(region, m, 1)))))).collect();
        edits.push((line, line, helper.clone()));
        apply(source, &edits)
    };
    let mut result: Vec<Text> = vec![];
    if tests.len() > 1 {
        result.push(build(&tests.iter().collect::<Vec<_>>()));
    }
    for m in tests.iter().take(LIMIT + 2) {
        result.push(build(&[m]));
    }
    uniq(result)
}

pub fn variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let mut out: Vec<(String, Text)> = vec![];
    out.extend(symbol_pointers(source, name).into_iter().map(|t| (SYMBOL.to_string(), t)));
    out.extend(split_temporaries(source, name)?.into_iter().map(|t| (SPLIT.to_string(), t)));
    out.extend(for_loops(source, name)?.into_iter().map(|t| (FOR.to_string(), t)));
    out.extend(nonzero_tests(source, name).into_iter().map(|t| (NONZERO.to_string(), t)));
    let _ = rstrip;
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "block_register_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Err(()) => "ni".to_string(),
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
        }),
        _ => None,
    }
}
