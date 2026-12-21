//! example_lifetime_repairs.py: hypotheses from captured matches (`branches`, `loop_values`, `float_calls`, `scalar_chains`,
//! `success_pointers`, `variants`; each takes `(source, name, header)`).
//! Complete for every argument; a flow nested beyond `local_flow::MAX_DEPTH`, or a place where the Python raises, is handed back (`ni`).
use super::call_lifetime_repairs::block_path;
use super::csource::{blank, sub_with};
use super::integer_repair_support::{edit, locals_for, split_args, view, View};
use super::local_flow::analyze_checked;
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, rstrip, Edit};
use super::wave21a_util::*;
use super::wave3_m_util::{fullmatch, strip};
use super::cs;
use crate::pyre::{Regex, DOTALL};
use std::collections::BTreeSet;

const IDENT: &str = r"[A-Za-z_]\w*";
type Caps = Vec<Option<usize>>;
type Out = Vec<(&'static str, Text)>;

fn type_pat() -> String {
    format!(r"(?!(?:return|goto|case|break|continue|if|else|while|for|switch)\b)(?:unsigned\s+(?:char|short|int)|signed\s+(?:char|short|int)|[su](?:8|16|32)|int|char|short|float|double|f32|f64|{IDENT})")
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn idents(t: &[char]) -> Vec<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn ident_set(t: &[char]) -> BTreeSet<Text> {
    idents(t).into_iter().collect()
}

fn context(source: &[char], name: &[char], header: &[char], pointer_only: bool) -> Option<View> {
    let part = view(source, name)?;
    let scanned: &[char] = if pointer_only { part.body() } else { &part.clean };
    if part.end - part.opening > 20000 || re(r"\b(?:volatile|asm|__asm__|setjmp|longjmp)\b").search(scanned, 0).is_some() {
        return None;
    }
    if !pointer_only {
        let words = ident_set(part.body());
        let bh = blank(header);
        for declaration in finditer(&re(r"\btypedef\b[^;]*\bvolatile\b[^;]*;"), &bh, 0, bh.len()) {
            let d = &bh[declaration[0].unwrap()..declaration[1].unwrap()];
            if let Some(alias) = re(&format!(r"({IDENT})\s*;\s*$")).search(d, 0) {
                if words.contains(group(d, &alias, 1)) {
                    return None;
                }
            }
        }
        let skip: Vec<Text> = ["int", "char", "short", "long", "unsigned", "signed", "float", "double", "u8", "u16", "u32", "s8", "s16", "s32"].iter().map(|s| cs(s)).collect();
        for hit in finditer(&re(r"\bvolatile\b([^;]*);"), &bh, 0, bh.len()) {
            let names: BTreeSet<Text> = ident_set(group(&bh, &hit, 1)).into_iter().filter(|n| !skip.contains(n)).collect();
            if names.iter().any(|n| words.contains(n)) {
                return None;
            }
        }
    }
    let both = joined(source, header);
    let macros: BTreeSet<Text> = finditer(&re_m(&format!(r"^\s*#\s*define\s+({IDENT})")), &both, 0, both.len()).iter().map(|m| group(&both, m, 1).to_vec()).collect();
    if ident_set(part.body()).iter().any(|w| macros.contains(w)) {
        return None;
    }
    Some(part)
}

/// An insertion-ordered dict from names to matches (a later key replaces in place).
struct Dict(Vec<(Text, Caps)>);
impl Dict {
    fn from(group_: &[Caps], clean: &[char]) -> Dict {
        let mut d: Vec<(Text, Caps)> = vec![];
        for m in group_ {
            let k = group(clean, m, 2).to_vec();
            match d.iter_mut().find(|(x, _)| *x == k) {
                Some(e) => e.1 = m.clone(),
                None => d.push((k, m.clone())),
            }
        }
        Dict(d)
    }
    fn get(&self, k: &[char]) -> Option<&Caps> {
        self.0.iter().find(|(x, _)| x[..] == *k).map(|e| &e.1)
    }
}

fn branches(source: &[char], name: &[char], header: &[char]) -> Out {
    let Some(part) = context(source, name, header, false) else { return vec![] };
    if re(r"\bgoto\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let tp = type_pat();
    // A type and its name are two words: with nothing required between them `gWidth = 0xA0;` read as the type `gWidt`
    // and the local `h`, and every candidate declared `gWidt h;` (18,941 of 18,961 measured trials did not compile).
    let decl_re = re(&format!(r"\s*({tp}(?:\s+\*?\s*|\s*\*\s*))({IDENT})\s*=\s*([^;{{}}]+);"));
    let mut result: Out = vec![];
    let body = part.body();
    let brace = re(r"\s*\{");
    let else_brace = re(r"\s*else\s*\{");
    for hit in finditer(&re(r"\bif\s*\("), body, 0, body.len()) {
        let start = part.opening + 1 + hit[0].unwrap();
        let Some(end) = close_paren(clean, part.opening + hit[1].unwrap()) else { continue };
        let Some(arm) = brace.match_at(&clean[end..], 0) else { continue };
        let a = end + arm[1].unwrap() - 1;
        let Some(b) = close(clean, a, '{', '}') else { continue };
        let Some(sibling) = else_brace.match_at(&clean[b..], 0) else { continue };
        let c = b + sibling[1].unwrap() - 1;
        let Some(d) = close(clean, c, '{', '}') else { continue };
        let mut groups: Vec<Vec<Caps>> = vec![];
        for (left, right) in [(a, b), (c, d)] {
            let mut declarations: Vec<Caps> = vec![];
            let mut pos = left + 1;
            while declarations.len() < 4 {
                if pos > right - 1 {
                    break;
                }
                let Some(m) = decl_re.match_at(&clean[..right - 1], pos) else { break };
                pos = m[1].unwrap();
                declarations.push(m);
            }
            groups.push(declarations);
        }
        let by_name = [Dict::from(&groups[0], clean), Dict::from(&groups[1], clean)];
        let common: Vec<Text> = by_name[0]
            .0
            .iter()
            .filter(|(v, m0)| by_name[1].get(v).map_or(false, |m1| strip(group(clean, m0, 1)) == strip(group(clean, m1, 1))))
            .map(|e| e.0.clone())
            .collect();
        let mut edits: Vec<Edit> = vec![];
        let mut decls: Vec<Text> = vec![];
        for var in &common {
            let (left, right) = (by_name[0].get(var).unwrap(), by_name[1].get(var).unwrap());
            let outside = cat(&[&clean[start..a + 1], &clean[b..c + 1]]);
            let v = esc(var);
            if re(&format!(r"\b{v}\b")).search(&outside, 0).is_some() || re(&format!(r"(?&)\s*(?:\(\s*)*{v}\b|(?:\.|->)\s*{v}\b")).search(&clean[a..d], 0).is_some() {
                continue;
            }
            let region = &clean[a..d];
            if finditer(&re(&format!(r"\b{tp}(?:\s+\*?\s*|\s*\*\s*){v}\s*(?=[=;,\[])")), region, 0, region.len()).len() != 2 {
                continue;
            }
            decls.push(cat(&[strip(group(clean, left, 1)), &cs(" "), var, &cs(";")]));
            for m in [left, right] {
                edits.push((m[0].unwrap(), m[1].unwrap(), cat(&[&cs("\n"), var, &cs(" = "), &source[m[6].unwrap()..m[7].unwrap()], &cs(";")])));
            }
        }
        if edits.is_empty() {
            continue;
        }
        let selected: BTreeSet<usize> = common
            .iter()
            .flat_map(|v| [by_name[0].get(v).unwrap(), by_name[1].get(v).unwrap()])
            .map(|m| m[0].unwrap())
            .filter(|s| edits.iter().any(|x| x.0 == *s))
            .collect();
        let build = |order: &dyn Fn(&[Caps]) -> Vec<Caps>| -> Vec<Edit> {
            let mut out: Vec<Edit> = vec![];
            for g in &groups {
                if g.is_empty() {
                    continue;
                }
                let mut declarations: Text = vec![];
                for m in g {
                    if !selected.contains(&m[0].unwrap()) {
                        declarations.extend(cat(&[strip(group(clean, m, 1)), &cs(" "), group(clean, m, 2), &cs(";\n")]));
                    }
                }
                let mut assignments: Text = vec![];
                for m in order(g) {
                    assignments.extend(cat(&[group(clean, &m, 2), &cs(" = "), &source[m[6].unwrap()..m[7].unwrap()], &cs(";\n")]));
                }
                out.push((g[0][0].unwrap(), g.last().unwrap()[1].unwrap(), cat(&[&cs("\n"), &declarations, &assignments])));
            }
            out
        };
        let plain = build(&|g: &[Caps]| g.to_vec());
        let mut e1 = plain.clone();
        e1.push((start, start, cat(&[&cs("{\n"), &decls.join(&'\n'), &cs("\n")])));
        e1.push((d, d, cs("\n}")));
        result.push(("shared_branch_locals", edit(source, &e1)));
        let parent = *block_path(&part, start).last().unwrap();
        let prefix = &clean[parent + 1..start];
        let declaration_prefix = format!(r"(?:\s*{tp}(?:\s+\*?\s*|\s*\*\s*){IDENT}\s*(?:=[^;{{}}]*)?;)*\s*");
        let parent_end = close(clean, parent, '{', '}').unwrap_or(clean.len());
        let outer = if d <= parent_end { cat(&[prefix, &clean[d..parent_end]]) } else { cat(&[prefix]) };
        if fullmatch(&[&cs(&declaration_prefix)], 0, prefix).is_some() && !common.iter().any(|v| re(&format!(r"\b{}\b", esc(v))).search(&outer, 0).is_some()) {
            let mut e2 = plain.clone();
            e2.push((start, start, cat(&[&cs("\n"), &decls.join(&'\n'), &cs("\n")])));
            result.push(("shared_branch_locals", edit(source, &e2)));
            let selected_names: Vec<Text> = groups[1].iter().filter(|m| selected.contains(&m[0].unwrap())).map(|m| group(clean, m, 2).to_vec()).collect();
            let alternatives = common.iter().map(|v| esc(v)).collect::<Vec<_>>().join("|");
            let independent_re = re(&format!(r"\b(?:{alternatives})\b|\+\+|--|[=,?:]|\b{IDENT}\s*\("));
            let cast = re(&format!(r"\(\s*{tp}\s*\*?\s*\)"));
            let mut independent = true;
            for g in &groups {
                for m in g {
                    let value = group(clean, m, 3);
                    let stripped = super::csource::sub(&cast, value, &[]);
                    if independent_re.search(&stripped, 0).is_some() {
                        independent = false;
                    }
                }
            }
            if selected_names.len() == decls.len() && independent {
                let pools: Vec<Dict> = groups.iter().map(|g| Dict::from(g, clean)).collect();
                let mut reordered: Vec<Edit> = vec![];
                for (gi, g) in groups.iter().enumerate() {
                    let mut declarations: Text = vec![];
                    for m in g {
                        if !selected.contains(&m[0].unwrap()) {
                            declarations.extend(cat(&[strip(group(clean, m, 1)), &cs(" "), group(clean, m, 2), &cs(";\n")]));
                        }
                    }
                    let mut order: Vec<Caps> = selected_names.iter().map(|v| pools[gi].get(v).unwrap().clone()).collect();
                    order.extend(g.iter().filter(|m| !selected.contains(&m[0].unwrap())).cloned());
                    let mut assignments: Text = vec![];
                    for m in &order {
                        assignments.extend(cat(&[group(clean, m, 2), &cs(" = "), &source[m[6].unwrap()..m[7].unwrap()], &cs(";\n")]));
                    }
                    reordered.push((g[0][0].unwrap(), g.last().unwrap()[1].unwrap(), cat(&[&cs("\n"), &declarations, &assignments])));
                }
                let lines: Vec<Text> = selected_names.iter().map(|v| cat(&[strip(group(clean, by_name[1].get(v).unwrap(), 1)), &cs(" "), v, &cs(";")])).collect();
                let mut e3 = reordered.clone();
                e3.push((start, start, cat(&[&cs("\n"), &lines.join(&'\n'), &cs("\n")])));
                result.push(("shared_branch_locals", edit(source, &e3)));
                let mut grouped: Vec<(Text, Vec<Text>)> = vec![];
                for var in &selected_names {
                    let typ = strip(group(clean, by_name[1].get(var).unwrap(), 1));
                    let mut e = typ.len();
                    while e > 0 && typ[e - 1] == '*' {
                        e -= 1;
                    }
                    let base = strip(&typ[..e]).to_vec();
                    let value = if typ.last() == Some(&'*') { cat(&[&cs("*"), var]) } else { var.clone() };
                    match grouped.last_mut() {
                        Some(l) if l.0 == base => l.1.push(value),
                        _ => grouped.push((base, vec![value])),
                    }
                }
                let text: Text = grouped.iter().map(|(b, vs)| cat(&[b, &cs(" "), &vs.join(&[',', ' '][..]), &cs(";")])).collect::<Vec<_>>().join(&'\n');
                let mut e4 = reordered;
                e4.push((start, start, cat(&[&text, &cs("\n")])));
                result.push(("shared_branch_locals", edit(source, &e4)));
            }
        }
    }
    let r = dedup(result);
    r.into_iter().take(8).collect()
}

fn write_re(var: &[char], trailing_b: bool) -> Regex {
    let v = esc(var);
    if trailing_b {
        re(&format!(r"\b{v}\s*(?:=(?!=)|\+\+|--|(?:[+*/&|^-]|<<|>>)=)|(?:\+\+|--)\s*{v}\b"))
    } else {
        re(&format!(r"\b{v}\s*(?:=(?!=)|\+\+|--|(?:[+*/&|^-]|<<|>>)=)|(?&)\s*(?:\(\s*)*{v}\b"))
    }
}

fn loop_values(source: &[char], name: &[char], header: &[char]) -> Result<Out, Bail> {
    let Some(part) = context(source, name, header, false) else { return Ok(vec![]) };
    let Some(flow) = analyze_checked(source, name, None, false)? else { return Ok(vec![]) };
    if source.windows(19).any(|w| w.iter().collect::<String>() == "__repair_exit_value") {
        return Ok(vec![]);
    }
    let clean = &part.clean;
    let body = part.body();
    let mut out: Out = vec![];
    for decl in locals_for(&part) {
        let var = decl.name(&part).to_vec();
        let ty = decl.type_(&part);
        if !["u8", "u16", "unsigned char", "unsigned short"].iter().any(|t| cs(t) == ty) || re(&format!(r"(?&)\s*(?:\(\s*)*{}\b", esc(&var))).search(body, 0).is_some() {
            continue;
        }
        let v = esc(&var);
        let region = &clean[part.opening..part.end];
        let latches = finditer(&re(&format!(r"\bwhile\s*\(\s*({v})\s*<\s*\d+\s*\)\s*;")), region, 0, region.len());
        if latches.is_empty() || latches.len() > 8 {
            continue;
        }
        let tail = part.opening + latches.last().unwrap()[1].unwrap();
        let span_ = &clean[tail..part.end - 1];
        let uses: Vec<Caps> = finditer(&re(&format!(r"\b{v}\b")), span_, 0, span_.len())
            .into_iter()
            .filter(|m| {
                let before = rstrip(&clean[tail..tail + m[0].unwrap()]);
                !(before.last() == Some(&'.') || (before.len() >= 2 && before[before.len() - 2..] == ['-', '>']))
            })
            .collect();
        if uses.is_empty() || write_re(&var, false).search(&clean[tail..part.end], 0).is_some() {
            continue;
        }
        let mut sites: Vec<usize> = vec![];
        for m in &latches {
            let p = part.opening + m[2].unwrap();
            if !sites.contains(&p) {
                sites.push(p);
            }
        }
        let wr = write_re(&var, true);
        let mut relevant: Vec<usize> = vec![];
        for &position in &sites {
            let Some(ni) = flow.nodes.iter().position(|n| n.start <= position && position < n.end) else { continue };
            let mut todo: Vec<usize> = flow.nodes[ni].successors.iter().copied().collect();
            let mut seen: BTreeSet<usize> = BTreeSet::new();
            while let Some(i) = todo.pop() {
                if !seen.insert(i) {
                    continue;
                }
                let node = &flow.nodes[i];
                let text = &clean[node.start..node.end];
                if node.start >= tail && node.uses.contains(&var) {
                    relevant.push(position);
                    break;
                }
                if wr.search(text, 0).is_some() {
                    continue;
                }
                todo.extend(node.successors.iter().copied());
            }
        }
        let sites = relevant;
        if sites.is_empty() {
            continue;
        }
        let generators: BTreeSet<usize> = (0..flow.nodes.len()).filter(|&i| sites.iter().any(|&p| flow.nodes[i].start <= p && p < flow.nodes[i].end)).collect();
        let mut seen: BTreeSet<(usize, bool)> = BTreeSet::new();
        let mut todo: Vec<(Option<usize>, bool)> = vec![(flow.entry, false)];
        let mut valid = true;
        while let Some((i, mut equal)) = todo.pop() {
            let Some(i) = i else { continue };
            if !seen.insert((i, equal)) {
                continue;
            }
            let node = &flow.nodes[i];
            let text = &clean[node.start..node.end];
            if node.start >= tail && node.uses.contains(&var) && !equal {
                valid = false;
                break;
            }
            if wr.search(text, 0).is_some() {
                equal = false;
            }
            if generators.contains(&i) {
                equal = true;
            }
            todo.extend(node.successors.iter().map(|&n| (Some(n), equal)));
        }
        if !valid {
            continue;
        }
        let mut edits: Vec<Edit> = vec![(part.opening + 1, part.opening + 1, cs("\nunsigned int __repair_exit_value;\n"))];
        for &p in &sites {
            edits.push((p, p + var.len(), cat(&[&cs("(__repair_exit_value = "), &var, &cs(")")])));
        }
        for m in &uses {
            edits.push((tail + m[0].unwrap(), tail + m[1].unwrap(), cs("__repair_exit_value")));
        }
        let candidate = edit(source, &edits);
        for switch in finditer(&re(r"\bswitch\s*\("), body, 0, body.len()) {
            let Some(condition) = close_paren(clean, part.opening + switch[1].unwrap()) else { continue };
            let Some(arm) = re(r"\s*\{").match_at(&clean[condition..], 0) else { continue };
            let opening = condition + arm[1].unwrap() - 1;
            let Some(end) = close(clean, opening, '{', '}') else { continue };
            let Some(label) = re(&format!(r"\s*({IDENT})\s*:(?!:)")).match_at(&clean[end..], 0) else { continue };
            let lname = group(&clean[end..], &label, 1).to_vec();
            let jumps = finditer(&re(&format!(r"\bgoto\s+{}\s*;", esc(&lname))), clean, 0, clean.len());
            if jumps.len() != 1 || !(opening < jumps[0][0].unwrap() && jumps[0][0].unwrap() < end) {
                continue;
            }
            let jump = &jumps[0];
            if *block_path(&part, jump[0].unwrap()).last().unwrap() != opening || re(r"\s*(?:case\b|default\b|\})").match_at(&clean[jump[1].unwrap()..], 0).is_none() {
                continue;
            }
            let mut e = edits.clone();
            e.push((jump[0].unwrap(), jump[1].unwrap(), cs("break;")));
            e.push((end + label[0].unwrap(), end + label[1].unwrap(), vec![]));
            out.push(("loop_exit_value", edit(source, &e)));
        }
        out.push(("loop_exit_value", candidate));
    }
    out.truncate(4);
    Ok(out)
}

fn float_calls(source: &[char], name: &[char], header: &[char]) -> Out {
    let Some(part) = context(source, name, header, false) else { return vec![] };
    if source.windows(18).any(|w| w.iter().collect::<String>() == "__repair_float_arg") {
        return vec![];
    }
    let clean = &part.clean;
    let body = part.body();
    let tp = type_pat();
    let sig = re(&format!(r"\b{}\s*\(([^;{{}}]*)\)\s*$", esc(name))).search(&clean[..part.opening], 0);
    let sig_text: Text = sig.as_ref().map(|m| group(&clean[..part.opening], m, 1).to_vec()).unwrap_or_default();
    let mut known: Vec<(Text, usize)> = vec![];
    let set_known = |known: &mut Vec<(Text, usize)>, k: Text, v: usize| match known.iter_mut().find(|(x, _)| *x == k) {
        Some(e) => e.1 = v,
        None => known.push((k, v)),
    };
    if sig.is_some() {
        let t = cat(&[&sig_text, &cs(",")]);
        for m in re(&format!(r"\b(?:f32|float)\s+({IDENT})\s*(?=[,)])")).find_all(&t) {
            set_known(&mut known, group(&t, &m, 1).to_vec(), part.opening);
        }
    }
    for declaration in finditer(&re(&format!(r"\b(?:f32|float)\s+({IDENT})\s*(?=[;=])")), body, 0, body.len()) {
        let pos = part.opening + 1 + declaration[0].unwrap();
        let prefix = rstrip(&clean[part.opening + 1..pos]);
        if prefix.is_empty() || ";{}".contains(*prefix.last().unwrap()) {
            set_known(&mut known, group(body, &declaration, 1).to_vec(), pos);
        }
    }
    let scan = cat(&[&sig_text, &cs(";"), body]);
    let names: Vec<Text> = known.iter().map(|e| e.0.clone()).collect();
    for var in names {
        let found = re(&format!(r"\b{tp}(?:\s+|\s*\*\s*){}\s*(?=[=;,)\[])", esc(&var))).find_all(&scan).len();
        if found != 1 {
            known.retain(|e| e.0 != var);
        }
    }
    let known_pos = |k: &[char]| known.iter().find(|e| e.0[..] == *k).map(|e| e.1);
    let mut result: Out = vec![];
    let call = re(&format!(r"(?:^|(?<=[;{{}}]))\s*({IDENT})\s*\("));
    let cast = cs(r"\s*\(\s*(?:s32|int|u32|unsigned int)\s*\)\s*\((.*)\)\s*");
    let float_lit = re(r"\b\d+(?:\.\d*)?(?:[eE][+-]?\d+)?[fF]\b");
    let any_lit = re(r"(?<!\w)\d+(?:\.\d*)?(?:[eE][+-]?\d+)?[fFlL]?");
    let bad_expr = re(&format!(r"[^\w\s.+*()/-]|\+\+|--|\b{IDENT}\s*\("));
    let bad_rest = re(&format!(r"\+\+|--|[=\[\].]|->|\b{IDENT}\s*\("));
    let semi = re(r"\s*;");
    for hit in finditer(&call, body, 0, body.len()) {
        let start = part.opening + 1 + hit[0].unwrap();
        let opening = part.opening + hit[1].unwrap();
        let Some(end) = close_paren(clean, opening) else { continue };
        let Some(semi_m) = semi.match_at(&clean[end..], 0) else { continue };
        let args = split_args(&clean[opening + 1..end - 1]);
        let mut edits: Vec<Edit> = vec![];
        let mut decls: Vec<Text> = vec![];
        let mut assigns: Vec<Text> = vec![];
        for (index, (a, b)) in args.iter().enumerate() {
            let (a, b) = (a + opening + 1, b + opening + 1);
            let piece = &clean[a..b];
            let Some(m) = fullmatch(&[&cast], DOTALL, piece) else { continue };
            let expr = group(piece, &m, 1).to_vec();
            let stripped = super::csource::sub(&float_lit, &expr, &[]);
            let words = ident_set(&stripped);
            if words.is_empty() || !words.iter().all(|w| known_pos(w).is_some()) || bad_expr.search(&expr, 0).is_some() {
                continue;
            }
            let bp_start = block_path(&part, start);
            let mut skip = false;
            for w in &words {
                let kp = known_pos(w).unwrap();
                if kp > start {
                    skip = true;
                    break;
                }
                if kp != part.opening {
                    let kb = block_path(&part, kp);
                    if bp_start.len() < kb.len() || bp_start[..kb.len()] != kb[..] {
                        skip = true;
                        break;
                    }
                }
            }
            if skip {
                continue;
            }
            if any_lit.find_all(&expr).iter().any(|m| {
                let lit = &expr[m[0].unwrap()..m[1].unwrap()];
                !matches!(lit.last(), Some('f' | 'F'))
            }) {
                continue;
            }
            let fresh = cs(&format!("__repair_float_arg{index}"));
            decls.push(cat(&[&cs("float "), &fresh, &cs(";")]));
            let (ms, me) = (a + m[2].unwrap(), a + m[3].unwrap());
            assigns.push(cat(&[&fresh, &cs(" = "), &source[ms..me], &cs(";")]));
            edits.push((ms, me, fresh));
        }
        if edits.len() < 2 {
            continue;
        }
        let rel: Vec<Edit> = edits.iter().map(|(a, b, v)| (a - (opening + 1), b - (opening + 1), v.clone())).collect();
        let rest = edit(&source[opening + 1..end - 1], &rel);
        if bad_rest.search(&rest, 0).is_some() {
            continue;
        }
        let all: Vec<Text> = decls.iter().chain(assigns.iter()).cloned().collect();
        edits.push((start, start, cat(&[&cs("{\n"), &all.join(&'\n'), &cs("\n")])));
        let stop = end + semi_m[1].unwrap();
        edits.push((stop, stop, cs("\n}")));
        result.push(("float_call_staging", edit(source, &edits)));
        let prefix = &clean[part.opening + 1..start];
        let mut aliases: Vec<(Text, Text, usize, usize)> = vec![];
        let mut cursor = prefix.len();
        let alias_re = re(&format!(r"\b({IDENT})\s*=\s*(-?\s*{IDENT})\s*;\s*$"));
        for _ in 0..3 {
            let cut = &prefix[..cursor];
            let matches = finditer(&alias_re, cut, 0, cut.len());
            let Some(m) = matches.last() else { break };
            let var = group(cut, m, 1).to_vec();
            let value = strip(group(cut, m, 2)).to_vec();
            let mut o = 0;
            while o < value.len() && value[o] == '-' {
                o += 1;
            }
            let origin = strip(&value[o..]).to_vec();
            if known_pos(&var).is_none() || known_pos(&origin).is_none() || var == origin {
                break;
            }
            let vw = esc(&var);
            let call_uses = re(&format!(r"\b{vw}\b")).find_all(&clean[opening + 1..end - 1]).len();
            let declarations = finditer(&re(&format!(r"\b(?:f32|float)\s+{vw}\s*;")), body, 0, body.len());
            if call_uses == 0
                || declarations.len() != 1
                || re(&format!(r"(?&)\s*(?:\(\s*)*{vw}\b")).search(body, 0).is_some()
                || re(&format!(r"\b{vw}\b")).search(&clean[end..part.end], 0).is_some()
            {
                break;
            }
            let declaration = part.opening + 1 + declarations[0][0].unwrap();
            let path = block_path(&part, declaration);
            let bs = block_path(&part, start);
            if declaration >= start || bs.len() < path.len() || bs[..path.len()] != path[..] {
                break;
            }
            aliases.push((var, value, part.opening + 1 + m[0].unwrap(), part.opening + 1 + m[1].unwrap()));
            cursor = m[0].unwrap();
        }
        if !aliases.is_empty() {
            let mut folded: Vec<Edit> = vec![];
            for (a, b, value) in &edits {
                let mut value = value.clone();
                for (var, expression, _, _) in &aliases {
                    let rep = cat(&[&cs("("), expression, &cs(")")]);
                    value = sub_with(&re(&format!(r"\b{}\b", esc(var))), &value, |_, _| rep.clone());
                }
                folded.push((*a, *b, value));
            }
            for (_, _, a, b) in &aliases {
                folded.push((*a, *b, vec![]));
            }
            result.insert(0, ("float_call_staging", edit(source, &folded)));
        }
    }
    result.truncate(4);
    result
}

fn scalar_chains(source: &[char], name: &[char], header: &[char]) -> Out {
    let Some(part) = context(source, name, header, false) else { return vec![] };
    let clean = &part.clean;
    let body = part.body();
    let mut result: Out = vec![];
    for decl in locals_for(&part) {
        let var = decl.name(&part).to_vec();
        let typ = decl.type_(&part).to_vec();
        let v = esc(&var);
        let Some(hit) = re(&format!(r"\b{v}\s*=(?!=)([^;{{}}]+);\s*{v}\s*=\s*({IDENT})\s*\+\s*{v}\s*;\s*([^;{{}}]+);")).search(body, 0) else { continue };
        let (load, second, statement) = (group(body, &hit, 1), group(body, &hit, 2), group(body, &hit, 3));
        if second == var {
            continue;
        }
        let word = re(&format!(r"\b{v}\b"));
        if word.search(load, 0).is_some() {
            continue;
        }
        let Some(assignment) = fullmatch(&[&cs(&format!(r"\s*({IDENT})\s*=(?!=)(.*)"))], DOTALL, statement) else { continue };
        let target = group(statement, &assignment, 1);
        if target == var || target == second {
            continue;
        }
        let rhs = group(statement, &assignment, 2);
        if word.find_all(rhs).len() != 2 {
            continue;
        }
        let both = cat(&[load, &cs(" "), rhs]);
        if re(&format!(r"\+\+|--|[=,?:]|\b{IDENT}\s*\(")).search(&both, 0).is_some() {
            continue;
        }
        if !["int", "s32", "u32", "unsigned int"].iter().any(|t| cs(t) == typ) || !(load.contains(&'*') || load.contains(&'[')) {
            continue;
        }
        let start = part.opening + 1 + hit[0].unwrap();
        let finish = part.opening + 1 + hit[1].unwrap();
        let tail = cat(&[&clean[decl.end..start.max(decl.end)], &clean[finish..part.end]]);
        if word.search(&tail, 0).is_some() {
            continue;
        }
        let expression = cat(&[&cs("(("), &typ, &cs(")("), second, &cs(" + ("), &typ, &cs(")("), load, &cs(")))")]);
        let replaced = sub_with(&word, rhs, |_, _| expression.clone());
        let replacement = cat(&[target, &cs(" = "), &replaced, &cs(";")]);
        result.push(("inline_scalar_chain", edit(source, &[(start, finish, replacement)])));
    }
    result.truncate(2);
    result
}

fn success_pointers(source: &[char], name: &[char], header: &[char]) -> Result<Out, Bail> {
    let Some(part) = context(source, name, header, true) else { return Ok(vec![]) };
    let clean = &part.clean;
    let body = part.body();
    let tp = type_pat();
    let pointers: BTreeSet<Text> = finditer(&re(&format!(r"\b{tp}\s*\*\s*({IDENT})\s*;")), body, 0, body.len()).iter().map(|m| group(body, m, 1).to_vec()).collect();
    let mut result: Out = vec![];
    let mut edits: Vec<Edit> = vec![];
    let pattern = format!(r"\b({IDENT})\s*=\s*({IDENT})\s*\([^;{{}}]*\);\s*({IDENT})\s*=\s*({IDENT})\s*;\s*if\s*\(\s*\1\s*!=\s*0\s*\)\s*(?:\{{\s*)?return\s+\1\s*;");
    for hit in finditer(&re(&pattern), body, 0, body.len()) {
        let (ptr, other) = (group(body, &hit, 3).to_vec(), group(body, &hit, 4).to_vec());
        let origins = finditer(&re(&format!(r"\b{tp}(?:\s*\*\s*{o}\s*;|\s+{o}\s*\[)", o = esc(&other))), clean, 0, clean.len());
        if origins.len() != 1 {
            continue;
        }
        let origin = origins[0][0].unwrap();
        let position = part.opening + 1 + hit[0].unwrap();
        let path = block_path(&part, origin);
        let bp = block_path(&part, position);
        if origin <= part.opening || origin >= position || bp.len() < path.len() || bp[..path.len()] != path[..] {
            continue;
        }
        let p = esc(&ptr);
        if !pointers.contains(&ptr) || ptr == other || re(&format!(r"(?&)\s*(?:\(\s*)*{p}\b")).search(body, 0).is_some() {
            continue;
        }
        let declarations = finditer(&re(&format!(r"\b{tp}\s*\*\s*{p}\s*;")), clean, 0, clean.len());
        if declarations.len() != 1 {
            continue;
        }
        let decl = &declarations[0];
        let path = block_path(&part, decl[0].unwrap());
        if decl[1].unwrap() > position || bp.len() < path.len() || bp[..path.len()] != path[..] {
            continue;
        }
        let text = &source[part.opening + 1 + hit[0].unwrap()..part.opening + 1 + hit[1].unwrap()];
        if text.contains(&'{') {
            continue;
        }
        let Some(assignment) = re(&format!(r"\b{p}\s*=\s*{}\s*;", esc(&other))).search(text, 0) else { return Err(Bail) };
        let (a0, a1) = (assignment[0].unwrap(), assignment[1].unwrap());
        let replacement = cat(&[&text[..a0], &text[a1..], &cs(" "), &text[a0..a1]]);
        edits.push((part.opening + 1 + hit[0].unwrap(), part.opening + 1 + hit[1].unwrap(), replacement));
        result.push(("success_pointer_update", edit(source, &[edits.last().unwrap().clone()])));
    }
    if edits.len() > 1 {
        result.insert(0, ("success_pointer_update", edit(source, &edits)));
    }
    result.truncate(4);
    Ok(result)
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Out, Bail> {
    let mut r = branches(source, name, header);
    r.extend(loop_values(source, name, header)?);
    r.extend(float_calls(source, name, header));
    r.extend(scalar_chains(source, name, header));
    r.extend(success_pointers(source, name, header)?);
    Ok(r)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    let (s, n, h) = (|| text(a[0]), || text(a[1]), || text(a[2]));
    let wrap = |r: Result<Out, Bail>| match r {
        Ok(r) => encode(&r),
        Err(_) => "ni".to_string(),
    };
    Some(match name {
        "example_lifetime_repairs.variants" => wrap(variants(&s(), &n(), &h())),
        "example_lifetime_repairs.branches" => encode(&branches(&s(), &n(), &h())),
        "example_lifetime_repairs.loop_values" => wrap(loop_values(&s(), &n(), &h())),
        "example_lifetime_repairs.float_calls" => encode(&float_calls(&s(), &n(), &h())),
        "example_lifetime_repairs.scalar_chains" => encode(&scalar_chains(&s(), &n(), &h())),
        "example_lifetime_repairs.success_pointers" => wrap(success_pointers(&s(), &n(), &h())),
        _ => "ni".to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str) -> Vec<(String, String)> {
        match variants(&cs(source), &cs("f"), &[]) {
            Ok(found) => found.into_iter().map(|(family, text)| (family.to_string(), text.iter().collect())).collect(),
            Err(_) => vec![],
        }
    }

    #[test]
    fn an_assignment_is_not_a_declaration_split_in_two() {
        // `gWidth = 0xA0;` read as the type `gWidt` and the local `h`
        let found = run("void f(s32 a) {\n    if (a == 1) {\n        gWidth = 0xA0;\n        gHeight = 0xF0;\n    } else {\n        gWidth = 0x140;\n    }\n}\n");
        assert!(found.iter().all(|(family, _)| family != "shared_branch_locals"), "{found:?}");
    }

    #[test]
    fn locals_both_arms_declare_still_move_out() {
        let source = "void f(s32 a) {\n    if (a) {\n        s32 n = a + 1;\n        g(n);\n    } else {\n        s32 n = a + 2;\n        g(n);\n    }\n}\n";
        let found = run(source);
        let shared: Vec<_> = found.iter().filter(|(family, _)| family == "shared_branch_locals").collect();
        assert!(!shared.is_empty());
        for (_, text) in shared {
            assert!(text.contains("s32 n;") && text.contains("n = a + 1;") && text.contains("n = a + 2;"), "{text}");
            assert!(crate::modules::candidate_shape::problems(&cs(source), &cs(text), &cs("f")).is_empty(), "{text}");
        }
    }
}
