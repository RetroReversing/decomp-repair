//! loop_storage_shapes.py (partly): `fresh`, `copy_setup_applies`, and `variants` on the inputs where it must answer `[]`.
//!
//! `variants` and `measured_copy_setup` read `local_flow.analyze`, `repair_localisation`, `allocator_call_guards`,
//! `integer_repair_support` and `pattern_repairs`, none of which is ported yet. `variants` only offers a child for a `do {` loop or a
//! `goto` label, so a source with neither text answers `[]` whatever those siblings say; any other source answers `None`
//! ("keep the Python"). `measured_copy_setup` is left to Python entirely.
use super::allocator_call_guards::dominators;
use super::csource::splitlines;
use super::equal_value_flow::macros_safe;
use super::integer_abi;
use super::integer_repair_support::{edit, refs};
use super::local_flow::analyze_checked;
use super::mips::abi_register_names;
use super::pattern_repairs::{close, re, re_m, slice, slice_from};
use super::wave21a_util::{esc, joined, Bail, Text};
use super::wave24a_util::fullmatch;
use super::wave3_m_util::strip;
use super::{cs, escape, rx};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `fresh(source, header, stem)`.
pub fn fresh(source: &[char], header: &[char], stem: &[char]) -> Vec<char> {
    let mut stem = stem.to_vec();
    let both: Vec<char> = source.iter().chain(['\n'].iter()).chain(header.iter()).copied().collect();
    while rx(&[&cs(r"\b"), &escape(&stem), &cs(r"\b")], 0).search(&both, 0).is_some() { stem.push('_'); }
    stem
}

pub const LIMIT: usize = 4;
const FAMILIES: [&str; 2] = ["explicit_loop_backedge", "row_number_staging"];

/// `variants(source, name, header='', arch=None, locations=None, *, mapped_only=False)` for `locations=None` (the repair
/// localisation evidence is then empty, so every offer is "broad"; a Locations object cannot travel the wire and the
/// dispatch declines it). `Err(Bail)`: a flow nested deeper than `local_flow::MAX_DEPTH`, left to the Python.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>, mapped_only: bool)
    -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(flow) = analyze_checked(source, name, None, false)? else { return Ok(vec![]) };
    let part = &flow.part;
    let dom = dominators(&flow);
    let names: Vec<Text> = flow.locals.iter().map(|d| d.name(part).to_vec()).collect();
    if !macros_safe(source, header, part.body(), &names) {
        return Ok(vec![]);
    }
    let context = joined(header, source);
    if re(r"\b(?:__LINE__|__COUNTER__|__FILE__)\b").search(&context, 0).is_some() {
        return Ok(vec![]);
    }
    // (broad, family, text): with no evidence every offer is broad, so the ranking below keeps their order.
    let mut result: Vec<(bool, &'static str, Text)> = vec![];
    let clean = &part.clean;
    let do_open = re(r"\bdo\s*\{");
    let leading_while = re(r"\s*while\s*\(");
    let semicolon = re(r"\s*;");
    let transfers = re(r"\b(?:break|continue|goto|case|default)\b|(?<!:):(?!:)");
    for hit in do_open.find_all(part.body()) {
        let (h0, h1) = (hit[0].unwrap(), hit[1].unwrap());
        let start = part.opening + 1 + h0;
        let opening = part.opening + h1;
        let Some(end) = close(clean, opening, '{', '}') else { continue };
        let Some(tail) = leading_while.match_at(slice_from(clean, end), 0) else { continue };
        let cond = end + tail[1].unwrap() - 1;
        let Some(stop) = close(clean, cond, '(', ')') else { continue };
        let Some(semi) = semicolon.match_at(slice_from(clean, stop), 0) else { continue };
        let body = slice(clean, opening + 1, end - 1);
        // Preserve the original body scope; loop-directed transfers cannot simply
        // become transfers to an enclosing loop/switch after removing this do.
        if transfers.search(body, 0).is_some() {
            continue;
        }
        let label = fresh(source, header, &cs("__repair_rows"));
        let text = cat(&[&label[..], &cs(": ")[..], slice(source, opening, end), &cs("\nif (")[..], slice(source, cond + 1, stop - 1), &cs(") goto ")[..], &label[..], &[';']]);
        result.push((true, FAMILIES[0], edit(source, &[(start, stop + semi[1].unwrap(), text)])));
    }
    let if_open = re(r"\bif\s*\(");
    let reserved = re(r"\b(?:goto|return|break|continue|for|while|do|switch)\b");
    let macro_define = re_m(r"^\s*#\s*define(?:[^\n\\]|\\[^\n]|\\\n)*");
    for (label, index) in &flow.labels {
        let jumps: Vec<usize> = flow.gotos.iter().filter(|(_, key)| key == label).map(|(i, _)| *i).collect();
        if jumps.len() != 1 {
            continue;
        }
        let begin = flow.nodes[*index].end;
        let jump = &flow.nodes[jumps[0]];
        if jump.start <= begin {
            continue;
        }
        // A plain conditional latch with the sole backedge. Its counter's next
        // value is committed before evaluating this exact original condition.
        let mut latch = None;
        let latch_goto = format!(r"\s*goto\s+{}\s*;", esc(label));
        for hit in if_open.find_all(slice(clean, begin, jump.start)) {
            let start = begin + hit[0].unwrap();
            let opening = begin + hit[1].unwrap() - 1;
            let Some(end) = close(clean, opening, '(', ')') else { continue };
            if fullmatch(&latch_goto, slice(clean, end, jump.end)).is_some() {
                latch = Some((start, opening, end));
            }
        }
        let Some((start, opening, end)) = latch else { continue };
        for decl in &flow.locals {
            let counter = decl.name(part);
            if integer_abi::scalar(decl.type_(part), &context, arch, &[]) != Some((32, false)) {
                continue;
            }
            let word = re(&format!(r"\b{}\b", esc(counter)));
            if word.search(slice(clean, opening, end), 0).is_none() {
                continue;
            }
            let updates = re(&format!(r"\b{}\s*\+\+\s*;", esc(counter))).find_all(slice(clean, begin, start));
            if updates.len() != 1 {
                continue;
            }
            let update = &updates[0];
            let (lo, hi) = (begin + update[0].unwrap(), begin + update[1].unwrap());
            let Some(defining) = flow.nodes.iter().position(|n| n.start <= lo && lo < n.end) else { continue };
            let node = &flow.nodes[defining];
            if strip(slice(clean, node.start, node.end)) != strip(slice(slice(clean, begin, start), update[0].unwrap(), update[1].unwrap())) {
                continue;
            }
            let empty = BTreeSet::new();
            let affected = flow.nodes.iter().enumerate().filter(|(_, n)| hi <= n.start && n.start <= start).map(|(i, _)| i);
            if affected.into_iter().any(|i| !dom.get(&i).unwrap_or(&empty).contains(&defining)) {
                continue;
            }
            let remainder = slice(clean, hi, start);
            if reserved.search(remainder, 0).is_some() {
                continue;
            }
            let c = esc(counter);
            let writes = re(&format!(r"\b{c}\s*(?:\+\+|--|(?:<<|>>|[+*/%&|^\-])?=(?!=))|(?:\+\+|--)\s*\b{c}\b"));
            if writes.search(remainder, 0).is_some() {
                continue;
            }
            let both: Vec<char> = [source, &['\n'][..], header].concat();
            if macro_define.find_all(&both).iter().any(|m| word.search(slice(&both, m[0].unwrap(), m[1].unwrap()), 0).is_some()) {
                continue;
            }
            let next_value = fresh(source, header, &cs("__repair_row_number"));
            let mut changes: Vec<(usize, usize, Text)> = vec![
                (decl.end, decl.end, cat(&[&cs("\n  ")[..], decl.type_(part), &[' '], &next_value[..], &[';']])),
                (lo, hi, cat(&[&next_value[..], &cs(" = ")[..], counter, &cs(" + 1;")[..]])),
                (start, start, cat(&[counter, &cs(" = ")[..], &next_value[..], &cs(";\n        ")[..]])),
            ];
            for (a, b) in refs(part, decl) {
                if hi <= a && a < start {
                    changes.push((a, b, next_value.clone()));
                }
            }
            result.push((true, FAMILIES[1], edit(source, &changes)));
        }
    }
    // Rank whole loop hypotheses, never split edits or infer a match from a line.
    // Stable sorting preserves broad order when mappings are absent or stale.
    let mut selected: Vec<(&'static str, Text)> = vec![];
    let mut broad_backedges = 0;
    result.sort_by_key(|item| item.0);
    for (broad, family, text) in result {
        if mapped_only && broad {
            continue;
        }
        if broad && family == FAMILIES[0] {
            if broad_backedges >= 2 {
                continue; // keep counter proposals in the unguided shortlist too
            }
            broad_backedges += 1;
        }
        if !selected.iter().any(|(f, t)| *f == family && *t == text) {
            selected.push((family, text));
        }
        if selected.len() == LIMIT {
            break;
        }
    }
    Ok(selected)
}

fn copy_setup(asm: &[char]) -> Option<Option<([i128; 6], i128)>> {
    let contains = |n: &str| { let n: Vec<char> = n.chars().collect(); asm.windows(n.len()).any(|w| w == n.as_slice()) };
    if !contains("slti") || !contains("bnez") { return Some(None); }
    let named = abi_register_names(asm)?;
    let comment = rx(&[&cs(r"/\*.*?\*/|#.*")], 0);
    let lines: Vec<Vec<char>> = splitlines(&named).iter().filter_map(|raw| {
        let cleaned = super::wave3_m_util::sub(&comment, &[], raw, 0);
        let t = super::wave3_m_util::strip(&cleaned).to_vec();
        if t.is_empty() { None } else { Some(t) }
    }).collect();
    let joined: Vec<Vec<char>> = lines.iter().map(|l| {
        let mut out = vec![];
        for w in l.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
            if !out.is_empty() { out.push(' '); }
            out.extend_from_slice(w);
        }
        out
    }).collect();
    let text: Vec<char> = joined.join(&'\n');
    let mv = rx(&[&cs(r"^addu (\$\w+), (\$\w+), \$zero$")], crate::pyre::MULTILINE);
    let text = super::csource::sub_with(&mv, &text, |t, m| {
        let g = |n: usize| t[m[2 * n].unwrap()..m[2 * n + 1].unwrap()].to_vec();
        [cs("move "), g(1), cs(", "), g(2)].concat()
    });
    const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";
    let prefix = rx(&[&cs(&format!(
        r"^move (\$t\d), \$a0\nlw \$v0, ({NUM})\(\1\)\nsw \$v0, ({NUM})\(\$a1\)\nlw \$v0, ({NUM})\(\1\)\nmove (\$t\d), \$zero\nsw \$v0, ({NUM})\(\$a1\)\nlw \$v0, ({NUM})\(\1\)\nmove \$a3, \1\nmove \$a2, \$a1\nsw \$v0, ({NUM})\(\$a1\)\n(\.L\w+):$"))], crate::pyre::MULTILINE);
    let Some(p) = prefix.search(&text, 0) else { return Some(None) };
    let g = |n: usize| -> Vec<char> { text[p[2 * n].unwrap()..p[2 * n + 1].unwrap()].to_vec() };
    if g(1) == g(5) { return Some(None); }
    let (count, label) = (escape(&g(5)), escape(&g(9)));
    let rest = &text[p[1].unwrap()..];
    let lp = rx(&[&cs(r"^addiu "), &count, &cs(", "), &count, &cs(&format!(r", (?:0x1|1)\naddiu \$a3, \$a3, (?:0x4|4)\nsw \$v0, {NUM}\(\$a2\)\nslti \$v0, ")), &count,
        &cs(&format!(r", ({NUM})\nbnez \$v0, ")), &label, &cs(r"\naddiu \$a2, \$a2, (?:0x4|4)$")], crate::pyre::MULTILINE);
    let Some(lm) = lp.search(rest, 0) else { return Some(None) };
    let int_of = |t: &[char]| super::integer_repair_support::integer(t);
    let offsets = [
        int_of(&g(2))?, int_of(&g(3))?,
        int_of(&g(4))?, int_of(&g(6))?,
        int_of(&g(7))?, int_of(&g(8))?,
    ];
    let limit = int_of(&rest[lm[2].unwrap()..lm[3].unwrap()])?;
    Some(Some((offsets, limit)))
}

/// `copy_setup_applies(asm)`. `None`: a numeric register the Python reads in its own way.
pub fn copy_setup_applies(asm: &[char]) -> Option<bool> {
    Some(copy_setup(asm)?.is_some())
}

/// `measured_copy_setup(source, name, asm, header='')`.
pub fn measured_copy_setup(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Option<Text>> {
    let needle: Vec<char> = "M2C_FIELD".chars().collect();
    if !source.windows(needle.len()).any(|w| w == needle.as_slice()) {
        return Some(None);
    }
    let Some((offsets, limit)) = copy_setup(asm)? else { return Some(None) };
    let Some(part) = super::integer_repair_support::view(source, name) else { return Some(None) };
    const IDENT: &str = r"[A-Za-z_]\w*";
    const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";
    let pref_re = re(&format!(r"\bvoid\s+{}\(void \*({IDENT}), void \*({IDENT})\)\s*$", esc(name)));
    let Some(pm) = pref_re.search(&part.clean[..part.opening], 0) else { return Some(None) };
    let src_t = &part.clean[pm[2].unwrap()..pm[3].unwrap()];
    let dst_t = &part.clean[pm[4].unwrap()..pm[5].unwrap()];
    let (src_s, dst_s) = (esc(src_t), esc(dst_t));
    let word = || format!(r"M2C_FIELD\({dst_s}, s32 \*, ({NUM})\) = \(s32\) M2C_FIELD\({src_s}, s32 \*, ({NUM})\);");
    let setup_pat = format!(
        r"^[ \t]*{}\s*({IDENT}) = (?:0|0x0);\s*{}\n([ \t]*({IDENT}) = {src_s};\n[ \t]*({IDENT}) = {dst_s};\n)([ \t]*{}\n)[ \t]*(do\s*\{{|(__repair_rows_*)\s*:\s*\{{)",
        word(), word(), word()
    );
    let setup_re = re_m(&setup_pat);
    let body_slice = &part.clean[part.opening + 1..part.end];
    let Some(sm) = setup_re.search(body_slice, 0) else { return Some(None) };
    let g = |k: usize| -> Option<&[char]> { Some(&body_slice[sm[2 * k]?..sm[2 * k + 1]?]) };
    let (d0, s0, count, d1, s1) = (g(1)?, g(2)?, g(3)?, g(4)?, g(5)?);
    let (copies_span, from, to, last_span) = ((sm[12]?, sm[13]?), g(7)?, g(8)?, (sm[18]?, sm[19]?));
    let (d2, s2) = (g(10)?, g(11)?);
    let label_opt = g(13);
    if from == src_t || from == dst_t || to == src_t || to == dst_t || from == to {
        return Some(None);
    }
    let int_of = |t: &[char]| super::integer_repair_support::integer(t);
    let got_offsets = [int_of(s0)?, int_of(d0)?, int_of(s1)?, int_of(d1)?, int_of(s2)?, int_of(d2)?];
    if got_offsets != offsets {
        return Some(None);
    }
    let start = part.opening + 1;
    let opening = start + sm[1]? - 1;
    let Some(end) = close(&part.clean, opening, '{', '}') else { return Some(None) };
    let count_s = esc(count);
    let tail = &part.clean[end..part.end];
    let latch_pat = match label_opt {
        Some(lbl) => format!(r"\s*if \({count_s} < ({NUM})\) goto {};", esc(lbl)),
        None => format!(r"\s*while \({count_s} < ({NUM})\);"),
    };
    let Some(cm) = re(&latch_pat).match_at(tail, 0) else { return Some(None) };
    if int_of(&tail[cm[2]?..cm[3]?])? != limit {
        return Some(None);
    }
    let loop_body = &part.clean[opening + 1..end - 1];
    if re(&format!(r"\b{count_s} \+= (?:1|0x1);")).search(loop_body, 0).is_none()
        || re(&format!(r"\b{} \+= (?:4|0x4);", esc(from))).search(loop_body, 0).is_none()
        || re(&format!(r"\b{} \+= (?:4|0x4);", esc(to))).search(loop_body, 0).is_none()
    {
        return Some(None);
    }
    let swapped = cat(&[
        &source[start + last_span.0..start + last_span.1],
        &source[start + copies_span.0..start + copies_span.1],
    ]);
    let candidate = edit(source, &[(start + copies_span.0, start + last_span.1, swapped)]);
    if label_opt.is_some() {
        return Some(Some(candidate));
    }
    if re(r"\bdo\s*\{").find_all(part.body()).len() != 1 {
        return Some(None);
    }
    let vars = variants(&candidate, name, header, Some(&cs("mips")), false).ok()?;
    Some(vars.into_iter().find(|(f, _)| *f == "explicit_loop_backedge").map(|(_, t)| t))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_storage_shapes.fresh" => Some(s(&fresh(&text(a[0]), &text(a[1]), &text(a[2])))),
        "loop_storage_shapes.copy_setup_applies" => Some(copy_setup_applies(&text(a[0])).map_or("ni".into(), b)),
        "loop_storage_shapes.measured_copy_setup" => {
            if a.len() < 3 || a[0] == "none" || a[1] == "none" || a[2] == "none" {
                return Some("ni".into());
            }
            let header = a.get(3).map_or(vec![], |h| if *h == "none" { vec![] } else { text(h) });
            Some(match measured_copy_setup(&text(a[0]), &text(a[1]), &text(a[2]), &header) {
                Some(Some(t)) => s(&t),
                Some(None) => "none".into(),
                None => "ni".into(),
            })
        }
        "loop_storage_shapes.variants" => {
            // Python: variants(source, name, header='', arch=None, locations=None, *, mapped_only=False). A Locations
            // object cannot travel the wire (the caller keeps the Python for it).
            if a.len() < 2 || a[0] == "none" || a[1] == "none" || a.get(4).map_or(false, |l| *l != "none") {
                return Some("ni".into());
            }
            let header = a.get(2).map_or(vec![], |h| if *h == "none" { vec![] } else { text(h) });
            let arch = a.get(3).and_then(|x| if *x == "none" { None } else { Some(text(x)) });
            let mapped_only = a.get(5).map_or(false, |m| *m != "0" && *m != "none");
            match variants(&text(a[0]), &text(a[1]), &header, arch.as_deref(), mapped_only) {
                Ok(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                Err(_) => "ni".into(),
            }
            .into()
        }
        _ => None,
    }
}

#[cfg(test)]
mod variant_tests {
    use super::super::fmt::wire;
    use super::*;

    fn run(src: &str, mapped_only: bool) -> Vec<(&'static str, String)> {
        let source: Vec<char> = src.chars().collect();
        variants(&source, &cs("f"), &[], Some(&cs("mips")), mapped_only)
            .unwrap()
            .into_iter()
            .map(|(f, t)| (f, t.iter().collect()))
            .collect()
    }

    #[test]
    fn a_do_while_becomes_a_labelled_backedge() {
        let src = "void f(int n) {\n    int i;\n    i = 0;\n    do {\n        g(i);\n        i++;\n    } while (i < n);\n}\n";
        let out = run(src, false);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, "explicit_loop_backedge");
        assert!(out[0].1.contains("__repair_rows: {"), "{}", out[0].1);
        assert!(out[0].1.contains("if (i < n) goto __repair_rows;"), "{}", out[0].1);
        assert!(!out[0].1.contains("do {"));
    }

    #[test]
    fn a_loop_body_that_transfers_control_is_left_alone() {
        let src = "void f(int n) {\n    int i;\n    i = 0;\n    do {\n        if (i > 3) break;\n        i++;\n    } while (i < n);\n}\n";
        assert!(run(src, false).is_empty());
    }

    #[test]
    fn without_mapped_lines_no_broad_offer_is_made_when_mapped_only() {
        let src = "void f(int n) {\n    int i;\n    i = 0;\n    do {\n        g(i);\n        i++;\n    } while (i < n);\n}\n";
        assert!(run(src, true).is_empty());
    }

    #[test]
    fn the_stem_is_made_fresh_against_the_source() {
        let src = "void f(int n) {\n    int __repair_rows;\n    int i;\n    i = 0;\n    do {\n        g(i);\n        i++;\n    } while (i < n);\n}\n";
        let out = run(src, false);
        assert!(out.is_empty() || out[0].1.contains("__repair_rows_: {"), "{:?}", out);
    }

    #[test]
    fn a_label_latch_stages_the_row_number() {
        let src = "void f(int n) {\n    unsigned int i;\n    i = 0;\nagain:\n    g(i);\n    i++;\n    h(i);\n    if (i < n) goto again;\n}\n";
        let out = run(src, false);
        assert!(out.iter().any(|(f, t)| *f == "row_number_staging" && t.contains("__repair_row_number = i + 1;") && t.contains("i = __repair_row_number;")), "{:?}", out);
    }

    #[test]
    fn dispatch_declines_a_locations_object_and_answers_none() {
        let (s, n) = (wire("void f(void) {\n    g();\n}\n"), wire("f"));
        let plain = dispatch("loop_storage_shapes.variants", &[&s, &n, &wire(""), &wire("mips"), "none"]).unwrap();
        assert_eq!(plain, "[]");
        assert_eq!(dispatch("loop_storage_shapes.variants", &[&s, &n, &wire(""), &wire("mips"), "[1]"]).unwrap(), "ni");
    }
}
