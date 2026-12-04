//! walk_reentry_repairs.py: four rewrites of m2c's form of a large collision sweep (staged pointer base, register name
//! merge, sibling counter merge, goto walk re-entry) and the measured pairs of them. `variants(source, name)` answers
//! `Err(())` (`ni`) where the Python would raise something its own `except` does not catch.
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close as past_close, finditer, group, re, slice, slice_from, Edit};
use super::saved_register_cascade as cascade;
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, escape};
use crate::pyre::{Regex, DOTALL};

type Text = Vec<char>;
type R<T> = Result<T, ()>;
type Child = (&'static str, Text);
const BASE_STAGE: &str = "pointer_base_stage";
const NAME_MERGE: &str = "register_name_merge";
const COUNTER_MERGE: &str = "sibling_counter_merge";
const WALK: &str = "goto_walk_reentry";
const MERGE_PAIR: &str = "sibling_loop_merge";
const WALK_CASCADE: &str = "walk_cascade";
const LIMIT: usize = 6;
const DECL: &str = r"(?m)^[ \t]*(?P<type>(?:unsigned\s+|signed\s+)?(?:[su](?:8|16|32)|int|short|char|void)\s*\**)\s*(?P<name>[A-Za-z_]\w*)\s*;[ \t]*\n";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn close(t: &[char], start: usize, l: char, r: char) -> Option<usize> {
    match past_close(t, start, l, r) {
        Some(p) if p != 0 => Some(p - 1),
        _ => None,
    }
}

/// A `_decls` entry: name, whole span, type span (offsets in `clean`).
struct D {
    name: Text,
    start: usize,
    end: usize,
    ty: Text,
}

fn decls(part: &View) -> Vec<D> {
    let r = re(DECL);
    let (ti, ni) = (r.names["type"], r.names["name"]);
    let mut out: Vec<D> = vec![];
    for m in finditer(&r, &part.clean, part.opening, part.end) {
        let d = D {
            name: part.clean[m[2 * ni].unwrap()..m[2 * ni + 1].unwrap()].to_vec(),
            start: m[0].unwrap(),
            end: m[1].unwrap(),
            ty: part.clean[m[2 * ti].unwrap()..m[2 * ti + 1].unwrap()].to_vec(),
        };
        match out.iter().position(|e| e.name == d.name) {
            Some(i) => out[i] = d,
            None => out.push(d),
        }
    }
    out
}
fn lookup<'a>(ds: &'a [D], name: &[char]) -> Option<&'a D> {
    ds.iter().find(|d| d.name == name)
}
fn nospace(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| c != ' ').collect()
}

fn base_stage(source: &[char], part: &View, _f: &[char]) -> R<Vec<Child>> {
    let mut out = vec![];
    let clean = &part.clean;
    let ds = decls(part);
    let p = re(&format!(
        r"({IDENT}) = ({IDENT});(\s*)({IDENT} = [^;]*[(\[]\1 \* \d+[)\]][^;]*;)(\s*)({IDENT}) = ([^;]*?) \+ \(\1 \* (\d+)\);"
    ));
    for hit in finditer(&p, clean, part.opening, part.end) {
        let g = |k: usize| group(clean, &hit, k);
        let (index, counter, pointer, base, scale) = (g(1), g(2), g(6), g(7), g(8));
        let Some(d) = lookup(&ds, pointer) else { continue };
        let mut hay = base.to_vec();
        hay.extend_from_slice(g(4)); // `other` is group 4
        // Python searches `base + other`; group 4 is `other`
        if re(&format!(r"\b{}\b", esc(pointer))).search(&hay, 0).is_some() {
            continue;
        }
        let void = nospace(&d.ty) == cs("void*");
        let (pt, bt, it, sc) = (st(pointer), st(base), st(index), st(scale));
        let first = if void { format!("{pt} = (void *) {bt};") } else { format!("{pt} = {bt};") };
        let step = if void { format!("{pt} = (char *) {pt} + ({it} * {sc});") } else { format!("{pt} = {pt} + ({it} * {sc});") };
        let text = format!("{first} {it} = {}; {step} {}", st(counter), st(slice(source, hit[8].unwrap(), hit[9].unwrap())));
        out.push((BASE_STAGE, edit(source, &[(hit[0].unwrap(), hit[1].unwrap(), cs(&text))])));
        if out.len() >= LIMIT {
            break;
        }
    }
    Ok(out)
}

fn rename(source: &[char], part: &View, names: &[Text], survivor: &[char]) -> R<Text> {
    let mut edits: Vec<Edit> = vec![];
    let ds = decls(part);
    for name in names {
        let d = lookup(&ds, name).ok_or(())?;
        edits.push((d.start, d.end, vec![]));
        let r = re(&format!(r"(?<![\w.>]){}\b", esc(name)));
        for u in finditer(&r, &part.clean, 0, part.end) {
            let s = u[0].unwrap();
            if s > part.opening && !(d.start <= s && s < d.end) {
                edits.push((s, u[1].unwrap(), survivor.to_vec()));
            }
        }
    }
    Ok(edit(source, &edits))
}

fn name_merge(source: &[char], part: &View, fname: &[char]) -> R<Vec<Child>> {
    let mut out: Vec<Child> = vec![];
    let ds = decls(part);
    let mut groups: Vec<(Text, Vec<Text>)> = vec![];
    let reg_re = cs(r"(var|temp)_(s[0-7]|fp)(?:_\d+)?");
    for d in &ds {
        if let Some(m) = fullmatch(&[&reg_re], 0, &d.name) {
            let reg = group(&d.name, &m, 2).to_vec();
            match groups.iter_mut().find(|g| g.0 == reg) {
                Some(g) => g.1.push(d.name.clone()),
                None => groups.push((reg, vec![d.name.clone()])),
            }
        }
    }
    groups.sort_by(|a, b| a.0.cmp(&b.0));
    for (_, names) in &groups {
        let var: Vec<&Text> = names.iter().filter(|n| n.starts_with(&cs("var_"))).collect();
        if var.len() >= 2 {
            let mut types: Vec<Text> = var.iter().map(|n| nospace(&lookup(&ds, n).unwrap().ty)).collect();
            types.sort();
            types.dedup();
            if types.len() == 1 {
                let survivor = var.iter().min_by_key(|n| n.len()).unwrap().to_vec();
                let others: Vec<Text> = var.iter().filter(|n| ***n != survivor).map(|n| (*n).clone()).collect();
                let merged = rename(source, part, &others, &survivor)?;
                out.push((NAME_MERGE, merged.clone()));
                for temp in names.iter().filter(|n| n.starts_with(&cs("temp_"))) {
                    let p2 = view(&merged, fname).ok_or(())?;
                    out.push((NAME_MERGE, rename(&merged, &p2, &[temp.clone()], &survivor)?));
                }
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    Ok(out)
}

fn counter_merge(source: &[char], part: &View, _f: &[char]) -> R<Vec<Child>> {
    let mut out = vec![];
    let clean = &part.clean;
    let ds = decls(part);
    let u16 = cs(r"u16|unsigned\s+short");
    let base_re = cs(r"(var_[a-z]\d)_\d+");
    let region = slice(clean, part.opening, part.end);
    for decl in &ds {
        if fullmatch(&[&u16], 0, strip(&decl.ty)).is_none() {
            continue;
        }
        let Some(b) = fullmatch(&[&base_re], 0, &decl.name) else { continue };
        let word = group(&decl.name, &b, 1).to_vec();
        let Some(wd) = lookup(&ds, &word) else { continue };
        let wt = st(strip(&wd.ty));
        if wt != "s32" && wt != "int" {
            continue;
        }
        let n = st(&decl.name);
        let ir = re(&format!(r"{n} = 0;(\s*)if \({n} < ([^;{{}}]*)\)"));
        let Some(init) = ir.search(region, 0) else { continue };
        let at = part.opening + init[0].unwrap();
        let mut flag: Option<Text> = None;
        let pre = slice(clean, part.opening, at);
        let cr = re(&format!(r"if \(({IDENT}) != 0\)"));
        for c in cr.find_all(pre) {
            flag = Some(group(pre, &c, 1).to_vec());
        }
        let Some(flag) = flag else { continue };
        let w = st(&word);
        let cond = st(slice(source, part.opening + init[4].unwrap(), part.opening + init[5].unwrap()));
        let mut edits: Vec<Edit> = vec![
            (decl.start, decl.end, vec![]),
            (at, part.opening + init[1].unwrap(), cs(&format!("{w} = 0;{}if ({} < {cond})", st(group(region, &init, 1)), st(&flag)))),
        ];
        let ur = re(&format!(r"(?<![\w.>]){n}\b"));
        for u in finditer(&ur, clean, 0, part.end) {
            let s = u[0].unwrap();
            if s <= part.opening || (at <= s && s < part.opening + init[1].unwrap()) || (decl.start <= s && s < decl.end) {
                continue;
            }
            let after = slice(clean, u[1].unwrap(), u[1].unwrap() + 3);
            let before = slice(clean, s.saturating_sub(7), s);
            let repl = if after.starts_with(&cs(" * ")) {
                format!("({w} & 0xFFFF)")
            } else if before.ends_with(&cs("while (")) && after.starts_with(&cs(" <")) {
                format!("((u32) ({w} & 0xFFFF))")
            } else {
                w.clone()
            };
            edits.push((s, u[1].unwrap(), cs(&repl)));
        }
        out.push((COUNTER_MERGE, edit(source, &edits)));
        if out.len() >= LIMIT {
            break;
        }
    }
    Ok(out)
}

fn walk(source: &[char], part: &View, _f: &[char]) -> R<Vec<Child>> {
    let mut out = vec![];
    let clean = &part.clean;
    let pre = slice(clean, 0, part.end);
    let lab = re(&format!(r"(?m)^([ \t]*)({IDENT})[ \t]*:(?!:)[ \t]*\n"));
    for label in finditer(&lab, pre, 0, pre.len()) {
        let (ls, le) = (label[0].unwrap(), label[1].unwrap());
        if ls < part.opening {
            continue;
        }
        let name = st(group(pre, &label, 2));
        let rest = slice(clean, le, part.end);
        let Some(head) = re(r"\s*([^;{}]+;)\s*if\s*\(").match_at(rest, 0) else { continue };
        let cond_open = le + head[1].unwrap() - 1;
        let Some(cond_close) = close(clean, cond_open, '(', ')') else { continue };
        let Some(brace) = re(r"\s*\{").match_at(slice_from(clean, cond_close + 1), 0) else { continue };
        let body_open = cond_close + brace[1].unwrap();
        let Some(body_close) = close(clean, body_open, '{', '}') else { continue };
        let body = slice(clean, body_open + 1, body_close);
        let shape_p = format!(
            r"\s*if \(({IDENT}) == NULL\)\s*\{{\s*(return [^;]*;)\s*\}}\s*if \((.*)\)\s*\{{\s*(\1 = [^;]*;)\s*continue;\s*\}}\s*"
        );
        let Some(shape) = fullmatch(&[&cs(&shape_p)], DOTALL, body) else { continue };
        let pointer = group(body, &shape, 1).to_vec();
        let tail_p = format!(
            r"\s*{p} = [^;]*;\s*if \({p} != NULL\)\s*\{{\s*goto {name};\s*\}}\s*(?=\}}\s*while\b)",
            p = esc(&pointer)
        );
        let after = slice_from(clean, body_close + 1);
        let Some(tail) = re(&tail_p).match_at(after, 0) else { continue };
        let mut hay = slice(clean, part.opening, ls).to_vec();
        hay.extend_from_slice(slice(clean, body_close + 1 + tail[1].unwrap(), part.end));
        if re(&format!(r"\bgoto\s+{name}\b")).search(&hay, 0).is_some() {
            continue;
        }
        let sub = |a: usize, b: usize| st(strip(slice(source, a, b)));
        let start_stmt = sub(le + head[2].unwrap(), le + head[3].unwrap());
        let cond = sub(cond_open + 1, cond_close);
        let bo = body_open + 1;
        let src_test = sub(bo + shape[6].unwrap(), bo + shape[7].unwrap());
        let src_next = sub(bo + shape[8].unwrap(), bo + shape[9].unwrap());
        let src_ret = sub(bo + shape[4].unwrap(), bo + shape[5].unwrap());
        let (walk_l, next_l) = (format!("{name}_walk"), format!("{name}_next"));
        let ind = st(group(pre, &label, 1));
        let ptr = st(&pointer);
        let text = format!(
            "{ind}goto {walk_l};\n{ind}{next_l}:\n{ind}{src_next}\n{ind}if ({ptr} == NULL) continue;\n{ind}{walk_l}:\n{ind}do\n{ind}{{\n{ind}  {start_stmt}\n{ind}  if ({cond})\n{ind}  {{\n{ind}    if ({ptr} != NULL)\n{ind}    {{\n{ind}      if (!({src_test})) goto {next_l};\n{ind}      {src_next}\n{ind}      break;\n{ind}    }}\n{ind}    else\n{ind}    {{\n{ind}      {src_ret}\n{ind}    }}\n{ind}  }}\n{ind}  {src_next}\n{ind}}} while ({ptr} != NULL);\n"
        );
        out.push((WALK, edit(source, &[(ls, body_close + 1 + tail[1].unwrap(), cs(&text))])));
        if out.len() >= LIMIT {
            break;
        }
    }
    Ok(out)
}

type Step = fn(&[char], &View, &[char]) -> R<Vec<Child>>;

fn first(source: &[char], name: &[char], step: Step) -> R<Option<Text>> {
    let Some(part) = view(source, name) else { return Ok(None) };
    Ok(step(source, &part, name)?.into_iter().next().map(|c| c.1))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let mut out: Vec<Child> = vec![];
    for step in [base_stage as Step, name_merge, counter_merge, walk] {
        out.extend(step(source, &part, name)?);
    }
    let merges: Vec<Text> = out.iter().filter(|c| c.0 == NAME_MERGE).map(|c| c.1.clone()).collect();
    for child in merges {
        if let Some(later) = first(&child, name, counter_merge)? {
            out.push((MERGE_PAIR, later));
        }
    }
    for child in cascade::biv_arm(source, &part) {
        let text = child.1;
        let masked = cascade::then(&text, name, cascade::mask_pair).unwrap_or(text);
        if let Some(walked) = first(&masked, name, walk)? {
            out.push((WALK_CASCADE, walked));
        }
    }
    Ok(out.into_iter().map(|(f, t)| (cs(f), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "walk_reentry_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Err(()) => "ni".to_string(),
            Ok(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
        }),
        _ => None,
    }
}
