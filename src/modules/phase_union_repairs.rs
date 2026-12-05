//! phase_union_repairs.py: share scratch storage across disjoint pointer/integer phases; never reinterpret a stored value.
//! Public (Python names): [`variants`]`(source, name, arch, flags, header)`, [`array_variants`], [`split_variants`],
//! [`pointer_declarations`], [`separated`], [`keep_lines`], [`FAMILIES`], [`LIMIT`]. `arch` is `Option<&[char]>`, `flags` the compiler flags.
//! `Err(Bail)` (answered `ni`): a flow nested beyond `local_flow::MAX_DEPTH`, or a function whose rewritten text no longer parses.
use super::allocator_call_guards::dominators;
use super::call_lifetime_repairs::block_path;
use super::csource::strip;
use super::equal_value_flow::macros_safe;
use super::integer_abi;
use super::integer_repair_support::{edit, locals_for, refs, split_args, view, Decl, View, IDENT};
use super::local_flow::{analyze_checked, disjoint, Flow};
use super::pattern_repairs::{close_paren, finditer, group, re, re_m};
use super::pointer_pair_repairs::{declarations, qualified_types};
use super::wave21a_util::{dedup, encode, esc, st, Bail, Text};
use super::wave24a_util::fullmatch;
use super::cs;
use std::collections::{BTreeMap, BTreeSet};

pub const FAMILIES: [&str; 3] = ["pointer_integer_phase_union", "integer_array_pointer_phase", "split_pointer_integer_phase"];
pub const LIMIT: usize = 8;

type Out = Vec<(&'static str, Text)>;

fn join(a: &[char], b: &[char]) -> Text {
    let mut t = a.to_vec();
    t.push('\n');
    t.extend_from_slice(b);
    t
}

fn words(t: &[char]) -> BTreeSet<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

/// `pointer_declarations(part)`: plain pointer declarations (initializers blanked for the escape/shadow guards) and, by the
/// declaration's start, the span of each initializer.
pub fn pointer_declarations(part: &View) -> (Vec<Decl>, BTreeMap<usize, (usize, usize)>) {
    let mut initializers = BTreeMap::new();
    let mut clean = part.clean.clone();
    let pattern = re(&format!(r"\b(?:struct\s+)?{IDENT}\s*\*+\s*({IDENT})\s*=([^;{{}}]+);"));
    for hit in finditer(&pattern, &part.clean, part.opening + 1, part.end) {
        let expr = group(&part.clean, &hit, 2);
        let n = esc(group(&part.clean, &hit, 1));
        if re(&format!(r"\b{n}\b|,")).search(expr, 0).is_some() {
            continue;
        }
        let mut start = hit[4].unwrap() - 1;
        while clean[start] != '=' {
            start -= 1;
        }
        initializers.insert(hit[0].unwrap(), (hit[4].unwrap(), hit[5].unwrap()));
        let end = hit[1].unwrap() - 1;
        for c in clean.iter_mut().take(end).skip(start) {
            if *c != '\n' {
                *c = ' ';
            }
        }
    }
    let mut blanked = part.clone();
    blanked.clean = clean;
    (declarations(&blanked, false), initializers)
}

/// `separated(flow, scalar, pointer, transition)`: a final pointer read may feed the assignment that starts the scalar phase.
pub fn separated(flow: &Flow, scalar: &Decl, pointer: &Decl, transition: usize) -> bool {
    let (a, b) = (scalar.name(&flow.part), pointer.name(&flow.part));
    for (index, node) in flow.nodes.iter().enumerate() {
        let live_or_def = |x: &[char]| node.live.contains(x) || node.defines.contains(x);
        if !(live_or_def(a) && live_or_def(b)) {
            continue;
        }
        if node.start <= scalar.start && scalar.start < node.end {
            continue;
        }
        if index != transition || !node.defines.contains(a) || node.uses.contains(a) || !node.uses.contains(b) {
            return false;
        }
        if node.successors.iter().any(|&i| flow.nodes[i].live.contains(b)) {
            return false;
        }
    }
    true
}

/// `keep_lines(text, replacement='')`.
pub fn keep_lines(text: &[char], replacement: &[char]) -> Text {
    let nl = |t: &[char]| t.iter().filter(|&&c| c == '\n').count();
    let mut out = replacement.to_vec();
    for _ in 0..nl(text).saturating_sub(nl(replacement)) {
        out.push('\n');
    }
    out
}

fn arch_known(arch: Option<&[char]>) -> bool {
    arch.map_or(false, |a| ["mips", "ppc", "x86", "arm", "thumb"].iter().any(|k| cs(k) == a))
}

/// The explicit 32-bit flag gate shared by `variants` and `array_variants`.
fn flag_gate(arch: Option<&[char]>, flags: &[Text]) -> bool {
    let has = |set: &[&str]| flags.iter().any(|f| set.iter().any(|s| cs(s) == *f));
    arch_known(arch) && has(&["-mgp32", "-m32", "-mabi=32"]) && !has(&["-m64", "-mgp64", "-mabi=64", "-mabi=n32"])
}

fn scalar(spelling: &[char], context: &[char], arch: Option<&[char]>) -> Option<(u32, bool)> {
    integer_abi::scalar(spelling, context, arch, &[])
}

fn is32(k: Option<(u32, bool)>) -> bool {
    matches!(k, Some((32, true)) | Some((32, false)))
}

/// `array_variants(source, name, arch, flags=(), header='')`: reuse an ended integer index for a later local-array call address.
pub fn array_variants(source: &[char], name: &[char], arch: Option<&[char]>, flags: &[Text], header: &[char]) -> Result<Out, Bail> {
    if !flag_gate(arch, flags) {
        return Ok(vec![]);
    }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if find_sub(source, "__repair_array_phase") || re(r"\b(?:asm|__asm__|setjmp|longjmp|goto)\b").search(part.body(), 0).is_some() {
        return Ok(vec![]);
    }
    let qualified = qualified_types(&join(header, source));
    let ctx = join(header, source);
    let clean = &part.clean;
    let scalars0: Vec<Decl> = locals_for(&part)
        .into_iter()
        .filter(|d| {
            words(d.type_(&part)).intersection(&qualified).next().is_none()
                && block_path(&part, d.start) == vec![part.opening]
                && is32(scalar(d.type_(&part), &ctx, arch))
        })
        .collect();
    let mut names: Vec<Text> = vec![];
    for d in &scalars0 {
        let n = d.name(&part).to_vec();
        if !names.contains(&n) {
            names.push(n);
        }
    }
    if !macros_safe(source, header, part.body(), &names) {
        return Ok(vec![]);
    }
    let sh = join(source, header);
    let macro_names: BTreeSet<Text> =
        re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")).find_all(&sh).iter().map(|m| group(&sh, m, 1).to_vec()).collect();
    if macro_names.contains(&cs("value"))
        || macro_names.contains(&cs("pointer"))
        || macro_names.iter().any(|m| re(&format!(r"\b{}\b", esc(m))).search(part.body(), 0).is_some())
    {
        return Ok(vec![]);
    }
    let Some(flow) = analyze_checked(source, name, Some(&scalars0), true)? else { return Ok(vec![]) };
    let scalars: Vec<Decl> = flow.locals.clone();
    let dom = dominators(&flow);
    let empty = BTreeSet::new();
    let body = part.body();
    let arrays = re(&format!(r"\b(s32|u32|int|unsigned\s+int)\s+({IDENT})\s*\[\s*(?:[1-9][0-9]?)\s*\]\s*;")).find_all(body);
    let mut calls: Vec<(usize, usize, usize)> = vec![];
    let region = &clean[part.opening + 1..part.end - 1];
    for hit in re_m(&format!(r"^[ \t]*({IDENT})\s*\(")).find_all(region) {
        let start = part.opening + 1 + hit[0].unwrap();
        let opening = part.opening + hit[1].unwrap();
        if let Some(end) = close_paren(clean, opening).filter(|&e| e != 0) {
            if re(r"\s*;").match_at(&clean[end..], 0).is_some() {
                calls.push((start, opening + 1, end - 1));
            }
        }
    }
    let mut out: Out = vec![];
    for array in &arrays {
        let buffer = group(body, array, 2).to_vec();
        let atype = group(body, array, 1).to_vec();
        let bf = esc(&buffer);
        let array_pos = part.opening + 1 + array[0].unwrap();
        if block_path(&part, array_pos) != vec![part.opening]
            || re(&format!(r"\b{IDENT}\s+\**\s*{bf}\s*(?=[;=,\[])")).find_all(body).len() != 1
        {
            continue;
        }
        if words(&atype).intersection(&qualified).next().is_some()
            || re(&format!(r"\b(?:volatile|const)\s+[^;{{}}]*\b{bf}\b")).search(body, 0).is_some()
        {
            continue;
        }
        for scalar_d in &scalars {
            let integer = scalar_d.name(&part).to_vec();
            let ig = esc(&integer);
            if re_m(&format!(r"^\s*#\s*define\b[^\n]*\b(?:{ig}|{bf})\b")).search(&sh, 0).is_some() {
                continue;
            }
            let writes = re(&format!(r"\b{bf}\s*\[[^;{{}}]*?\]\s*=(?!=)([^;{{}}]+);")).find_all(body);
            let idx = re(&format!(r"\[\s*{ig}\s*\]"));
            if !writes.iter().any(|w| idx.search(group(body, w, 1), 0).is_some()) {
                continue;
            }
            let sr = refs(&part, scalar_d);
            if sr.is_empty() {
                continue;
            }
            let definitions: Vec<usize> = flow
                .nodes
                .iter()
                .enumerate()
                .filter(|(_, n)| n.defines.contains(&integer) && !(n.start <= scalar_d.start && scalar_d.start < n.end))
                .map(|(i, _)| i)
                .collect();
            if flow.nodes.iter().enumerate().any(|(i, n)| {
                n.uses.contains(&integer) && !definitions.iter().any(|&j| j != i && dom.get(&i).unwrap_or(&empty).contains(&j))
            }) {
                continue;
            }
            let last_end = sr.last().unwrap().1;
            let mut uses: Vec<(usize, usize, usize)> = vec![];
            for &(call_start, begin, end) in &calls {
                if call_start <= last_end || block_path(&part, call_start) != vec![part.opening] {
                    continue;
                }
                for (lo, hi) in split_args(&clean[begin..end]) {
                    if strip(&clean[begin + lo..begin + hi]) == buffer.as_slice() {
                        uses.push((call_start, begin + lo, begin + hi));
                    }
                }
            }
            if uses.len() < 2 {
                continue;
            }
            let between = &clean[last_end.min(uses[0].0)..uses[0].0];
            if re(r"\b(?:if|else|for|while|do|switch|case|return|break|continue)\b|[{}:]|\?").search(between, 0).is_some() {
                continue;
            }
            let (itype, atype_s, iname, bname) = (st(scalar_d.type_(&part)), st(&atype), st(&integer), st(&buffer));
            let replacement = format!("union {{ {itype} value; {atype_s} *pointer; }} {iname};");
            let mut edits: Vec<(usize, usize, Text)> = vec![(scalar_d.start, scalar_d.end, cs(&replacement))];
            edits.extend(sr.iter().map(|r| (r.0, r.1, cs(&format!("{iname}.value")))));
            edits.extend(uses.iter().map(|u| (u.1, u.2, cs(&format!("{iname}.pointer")))));
            edits.push((uses[0].0, uses[0].0, cs(&format!("  /*__repair_array_phase*/\n  {iname}.pointer = {bname};\n"))));
            let candidate = edit(source, &edits);
            out.push((FAMILIES[1], candidate.clone()));
            let changed = view(&candidate, name).ok_or(Bail)?;
            let copy = re_m(&format!(
                r"(^[ \t]*({IDENT})\s*\([^;{{}}]*\);)\s*\n([ \t]*({IDENT})\s*=\s*{ig}\.value\s*;)"
            ));
            for hit in finditer(&copy, &changed.clean, changed.opening + 1, changed.end) {
                let dest = group(&changed.clean, &hit, 4).to_vec();
                let callee = group(&changed.clean, &hit, 2);
                let dest_decl = scalars.iter().find(|d| d.name(&part) == dest.as_slice() && d.type_(&part) == scalar_d.type_(&part));
                let call = group(&changed.clean, &hit, 1);
                if ["if", "while", "for", "switch", "sizeof"].iter().any(|k| cs(k) == callee)
                    || re(r"\+\+|--|<<=|>>=|(?<![=!<>])=(?!=)").search(call, 0).is_some()
                {
                    continue;
                }
                if dest_decl.is_none() || re(&format!(r"\b{}\b", esc(&dest))).search(call, 0).is_some() {
                    continue;
                }
                let before = candidate[hit[6].unwrap()..hit[7].unwrap()].to_vec();
                let callt = candidate[hit[2].unwrap()..hit[3].unwrap()].to_vec();
                let mut rep = before;
                rep.push('\n');
                rep.extend(callt);
                out.push((FAMILIES[1], edit(&candidate, &[(hit[0].unwrap(), hit[1].unwrap(), rep)])));
                break;
            }
            if out.len() >= LIMIT {
                let mut o = dedup(out);
                o.truncate(LIMIT);
                return Ok(o);
            }
        }
    }
    let mut o = dedup(out);
    o.truncate(LIMIT);
    Ok(o)
}

fn find_sub(t: &[char], s: &str) -> bool {
    let n = cs(s);
    t.windows(n.len()).any(|w| w == n.as_slice())
}

/// `split_variants(source, name, arch, header='')`: separate a generated union whose pointer and integer never share a live value.
pub fn split_variants(source: &[char], name: &[char], arch: Option<&[char]>, header: &[char]) -> Result<Out, Bail> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if !find_sub(part.body(), "__repair_phase_storage") {
        return Ok(vec![]);
    }
    let context = join(header, source);
    let declaration = re(&format!(
        r"\bunion\s*\{{\s*({IDENT}\s*\*)\s*pointer\s*;\s*({IDENT}|unsigned\s+int)\s+value\s*;\s*\}}\s*(__repair_phase_storage\w*)\s*;"
    ));
    let macros: BTreeSet<Text> =
        re_m(&format!(r"^\s*#\s*define\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    if macros.contains(&cs("pointer")) || macros.contains(&cs("value")) {
        return Ok(vec![]);
    }
    let body = part.body();
    let call_words: BTreeSet<Text> =
        re(&format!(r"\b({IDENT})\s*\(")).find_all(body).iter().map(|m| group(body, m, 1).to_vec()).collect();
    let called: Vec<&Text> = macros.intersection(&call_words).collect();
    let clean = &part.clean;
    let mut result: Out = vec![];
    for decl in finditer(&declaration, clean, part.opening + 1, part.end - 1) {
        let (ds, de) = (decl[0].unwrap(), decl[1].unwrap());
        if block_path(&part, ds) != vec![part.opening] {
            continue;
        }
        let (ptr_t, int_t, stored) = (group(clean, &decl, 1).to_vec(), group(clean, &decl, 2).to_vec(), group(clean, &decl, 3).to_vec());
        if !is32(scalar(&int_t, &context, arch)) {
            continue;
        }
        let mut pointer = stored.clone();
        pointer.extend(cs("_pointer"));
        let mut integer = stored.clone();
        integer.extend(cs("_value"));
        if re(&format!(r"\b(?:{}|{})\b", esc(&pointer), esc(&integer))).search(&context, 0).is_some() {
            continue;
        }
        let sg = esc(&stored);
        if re_m(&format!(r"^\s*#\s*define[^\n]*\b{sg}\b")).search(&context, 0).is_some() {
            continue;
        }
        if called.iter().any(|m| re(&format!(r"\b{}\s*\([^;{{}}]*\b{sg}\b", esc(m))).search(body, 0).is_some()) {
            continue;
        }
        let mut by_pointer: Vec<(usize, usize)> = vec![];
        let mut by_value: Vec<(usize, usize)> = vec![];
        let mut broke = false;
        let member_re = re(r"\s*\.\s*(pointer|value)\b");
        let amp = re(r"(?<!&)&(?!&)\s*(?:\(\s*)*$");
        for r in re(&format!(r"\b{sg}\b")).find_all(&clean[de..part.end - 1]) {
            let (start, stop) = (de + r[0].unwrap(), de + r[1].unwrap());
            let member = member_re.match_at(&clean[stop..], 0);
            let Some(member) = member else {
                broke = true;
                break;
            };
            if amp.search(&clean[..start], 0).is_some() {
                broke = true;
                break;
            }
            let which = group(&clean[stop..], &member, 1);
            let span = (start, stop + member[1].unwrap());
            if which == cs("pointer").as_slice() { by_pointer.push(span) } else { by_value.push(span) }
        }
        if broke || by_pointer.is_empty() || by_value.is_empty() {
            continue;
        }
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        edits.extend(by_pointer.iter().map(|&(a, b)| (a, b, pointer.clone())));
        edits.extend(by_value.iter().map(|&(a, b)| (a, b, integer.clone())));
        let decls = format!("{} {}; {} {};", st(&ptr_t), st(&pointer), st(&int_t), st(&integer));
        edits.push((ds, de, cs(&decls)));
        let candidate = edit(source, &edits);
        let Some(split) = view(&candidate, name) else { continue };
        let mut all = pointer_declarations(&split).0;
        all.extend(locals_for(&split));
        let declarations: Vec<Decl> = all.into_iter().filter(|d| d.name(&split) == pointer.as_slice() || d.name(&split) == integer.as_slice()).collect();
        if declarations.len() != 2 {
            continue;
        }
        let Some(flow) = analyze_checked(&candidate, name, Some(&declarations), false)? else { continue };
        if !disjoint(&flow, &declarations[0], &declarations[1]) {
            continue;
        }
        let dom = dominators(&flow);
        let empty = BTreeSet::new();
        let mut ok = true;
        for d in &declarations {
            let local = d.name(&split).to_vec();
            let defs: BTreeSet<usize> = flow
                .nodes
                .iter()
                .enumerate()
                .filter(|(_, n)| n.defines.contains(&local) && !(n.start <= d.start && d.start < n.end))
                .map(|(i, _)| i)
                .collect();
            if flow.nodes.iter().enumerate().any(|(i, n)| {
                n.uses.contains(&local) && !dom.get(&i).unwrap_or(&empty).iter().any(|j| *j != i && defs.contains(j))
            }) {
                ok = false;
                break;
            }
        }
        if ok {
            result.push((FAMILIES[2], candidate));
        }
    }
    result.truncate(LIMIT);
    Ok(result)
}

fn step_pattern(a: &str, b: &str) -> String {
    format!(r"\b(?:{a}|{b})\s*(?:[+\-*/%&|^]?=(?!=)|\+\+|--)|(?:\+\+|--)\s*\b(?:{a}|{b})\b")
}

/// `variants(source, name, arch, flags=(), header='')`.
pub fn variants(source: &[char], name: &[char], arch: Option<&[char]>, flags: &[Text], header: &[char]) -> Result<Out, Bail> {
    if !flag_gate(arch, flags) {
        return Ok(vec![]);
    }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__|setjmp|longjmp)\b").search(&part.clean, 0).is_some() {
        return Ok(vec![]);
    }
    let ctx = join(header, source);
    let qualified = qualified_types(&ctx);
    let (pointer_rows, initializers) = pointer_declarations(&part);
    let pointers: Vec<Decl> = pointer_rows.into_iter().filter(|d| words(d.type_(&part)).intersection(&qualified).next().is_none()).collect();
    let scalars: Vec<Decl> = locals_for(&part).into_iter().filter(|d| block_path(&part, d.start) == vec![part.opening]).collect();
    let mut declarations = pointers.clone();
    declarations.extend(scalars.iter().cloned());
    let Some(flow) = analyze_checked(source, name, Some(&declarations), false)? else { return Ok(vec![]) };
    let dom = dominators(&flow);
    let empty = BTreeSet::new();
    let sh = join(source, header);
    let macros: Vec<Text> = re_m(r"^\s*#\s*define\s+[^\n]+").find_all(&sh).iter().map(|m| sh[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let mut result: Out = split_variants(source, name, arch, header)?;
    let clean = &part.clean;
    for scalar_d in &scalars {
        let typ = scalar_d.type_(&part).to_vec();
        let ts = st(&typ);
        if !["u8", "unsigned char", "u32", "s32", "int", "unsigned int"].contains(&ts.as_str()) {
            continue;
        }
        let width = scalar(&typ, &ctx, arch);
        if !matches!(width, Some((8, false)) | Some((32, false)) | Some((32, true))) {
            continue;
        }
        let width = width.unwrap();
        let a = scalar_d.name(&part).to_vec();
        for pointer in &pointers {
            let b = pointer.name(&part).to_vec();
            if macros.iter().any(|m| {
                let w = words(m);
                w.contains(&a) || w.contains(&b)
            }) {
                continue;
            }
            let (sr, pr) = (refs(&part, scalar_d), refs(&part, pointer));
            if sr.is_empty() || pr.is_empty() {
                continue;
            }
            let Some(ti) = flow.nodes.iter().position(|n| n.start <= sr[0].0 && sr[0].0 < n.end) else { continue };
            let transition = &flow.nodes[ti];
            if fullmatch(&format!(r"\s*{}\s*=(?!=)[^;{{}}]+;\s*", esc(&a)), &clean[transition.start..transition.end]).is_none() {
                continue;
            }
            let after = &clean[sr[0].1..transition.end.max(sr[0].1)];
            let rhs: &[char] = match after.iter().position(|&c| c == '=') {
                Some(p) => &after[p + 1..],
                None => after,
            };
            if re(&step_pattern(&esc(&a), &esc(&b))).search(rhs, 0).is_some() {
                continue;
            }
            let plast = pr.last().unwrap();
            if plast.1 >= sr[0].0 && !(transition.start <= plast.0 && plast.0 < transition.end) {
                continue;
            }
            if !separated(&flow, scalar_d, pointer, ti) {
                continue;
            }
            let mut safe = true;
            for (k, decl) in [scalar_d, pointer].iter().enumerate() {
                let var = decl.name(&part).to_vec();
                let definitions: Vec<usize> = flow
                    .nodes
                    .iter()
                    .enumerate()
                    .filter(|(_, n)| n.defines.contains(&var) && (!(n.start <= decl.start && decl.start < n.end) || initializers.contains_key(&decl.start)))
                    .map(|(i, _)| i)
                    .collect();
                for (i, n) in flow.nodes.iter().enumerate() {
                    if n.uses.contains(&var) && !definitions.iter().any(|&j| j != i && dom.get(&i).unwrap_or(&empty).contains(&j)) {
                        safe = false;
                    }
                }
                let v = esc(&var);
                if (k == 1 || width.0 != 32)
                    && flow.nodes.iter().any(|n| {
                        re(&format!(r"\b{v}\s*(?:[+\-*/%&|^]=|\+\+|--)|(?:\+\+|--)\s*\b{v}\b")).search(&clean[n.start..n.end], 0).is_some()
                    })
                {
                    safe = false;
                }
            }
            if !safe {
                continue;
            }
            let fresh = "__repair_phase_storage";
            if find_sub(&sh, fresh) {
                continue;
            }
            let narrow = ts == "u8" || ts == "unsigned char";
            let word = if narrow { "unsigned int".to_string() } else { ts.clone() };
            let mut replacement = format!("union {{ {} pointer; {word} value; }} {fresh}", st(pointer.type_(&part)));
            if let Some(&(begin, end)) = initializers.get(&pointer.start) {
                replacement.push_str(&format!(" = {{{} }}", st(&source[begin..end])));
            }
            replacement.push(';');
            let repl = keep_lines(&source[pointer.start..pointer.end], &cs(&replacement));
            let mut edits: Vec<(usize, usize, Text)> = vec![
                (pointer.start, pointer.end, repl),
                (scalar_d.start, scalar_d.end, keep_lines(&source[scalar_d.start..scalar_d.end], &[])),
            ];
            edits.extend(pr.iter().map(|h| (h.0, h.1, cs(&format!("{fresh}.pointer")))));
            let mut covered: BTreeSet<usize> = BTreeSet::new();
            if narrow {
                let assign = re(r"\s*=(?!=)([^;{}]+);");
                for h in &sr {
                    if let Some(m) = assign.match_at(&clean[h.1..], 0) {
                        let Some(node) = flow.nodes.iter().find(|n| n.start <= h.0 && h.0 < n.end) else {
                            safe = false;
                            break;
                        };
                        if !strip(&clean[node.start..h.0.max(node.start)]).is_empty() {
                            safe = false;
                            break;
                        }
                        let end = h.1 + m[1].unwrap();
                        let (rs, rend) = (h.1 + m[2].unwrap(), h.1 + m[3].unwrap());
                        let mut rhs: Text = source[rs..rend].to_vec();
                        if re(&format!(r"=(?!=)|\b{}\b", esc(&a))).search(group(&clean[h.1..], &m, 1), 0).is_some() {
                            safe = false;
                            break;
                        }
                        for hit in pr.iter().rev() {
                            if rs <= hit.0 && hit.0 < hit.1 && hit.1 <= rend {
                                let (lo, hi) = (hit.0 - rs, hit.1 - rs);
                                let mut t = rhs[..lo].to_vec();
                                t.extend(cs(&format!("{fresh}.pointer")));
                                t.extend_from_slice(&rhs[hi..]);
                                rhs = t;
                            }
                        }
                        let value = format!("({ts})({})", st(&rhs));
                        let text = cs(&format!("{fresh}.value = {value};"));
                        edits.push((h.0, end, keep_lines(&source[h.0..end], &text)));
                        covered.insert(h.0);
                    }
                }
            }
            if !safe {
                continue;
            }
            for h in &sr {
                if !covered.contains(&h.0) {
                    let value = if narrow { format!("(({ts}){fresh}.value)") } else { format!("{fresh}.value") };
                    edits.push((h.0, h.1, cs(&value)));
                }
            }
            let prefix = cs(&format!("{fresh}.value ="));
            let assignments: Vec<(usize, usize)> = edits.iter().filter(|e| e.2.starts_with(&prefix)).map(|e| (e.0, e.1)).collect();
            let edits: Vec<(usize, usize, Text)> = edits
                .into_iter()
                .filter(|(s, e, _)| !assignments.iter().any(|&(lo, hi)| lo <= *s && s < e && *e <= hi && (*s, *e) != (lo, hi)))
                .collect();
            result.push((FAMILIES[0], edit(source, &edits)));
            if result.len() == LIMIT {
                return Ok(result);
            }
        }
    }
    Ok(dedup(result))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    let known = ["phase_union_repairs.variants", "phase_union_repairs.array_variants", "phase_union_repairs.split_variants"];
    if !known.contains(&name) {
        return None;
    }
    // (source, name, arch, flags, header) for variants and array_variants; (source, name, arch, header) for split_variants.
    let split = name.ends_with("split_variants");
    let want = if split { 4 } else { 5 };
    if a.len() < 3 || a.len() > want || a[0] == "none" || a[1] == "none" {
        return Some("ni".into());
    }
    let arch = if a[2] == "none" { None } else { Some(text(a[2])) };
    let (flags, header): (Vec<Text>, Text) = if split {
        (vec![], if a.len() == 4 { text(a[3]) } else { vec![] })
    } else {
        let flags = if a.len() >= 4 && a[3] != "none" { items(a[3]).iter().map(|f| text(f)).collect() } else { vec![] };
        (flags, if a.len() == 5 { text(a[4]) } else { vec![] })
    };
    let (src, func) = (text(a[0]), text(a[1]));
    let r = match name {
        "phase_union_repairs.variants" => variants(&src, &func, arch.as_deref(), &flags, &header),
        "phase_union_repairs.array_variants" => array_variants(&src, &func, arch.as_deref(), &flags, &header),
        _ => split_variants(&src, &func, arch.as_deref(), &header),
    };
    Some(match r {
        Ok(r) => encode(&r),
        Err(_) => "ni".into(),
    })
}
