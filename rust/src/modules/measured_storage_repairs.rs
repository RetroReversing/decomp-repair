//! measured_storage_repairs.py: source storage edits using specific MIPS address and store evidence (`delayed_pointer`,
//! `guarded_global_address`, `post_copy_store`, `stack_array_record`, `strided_fields`).
//!
//! Each answers `None` (`ni`, keep the Python) only where Python raises or turns unbounded: an integer literal too large for
//! an `i128`, or (in `guarded_global_address`) a symbol that is not a plain word, which Python splices into a pattern unescaped.
use super::call_lifetime_repairs::block_path;
use super::compiler_phase_repairs::fresh;
use super::csource::{blank, find, sub};
use super::escape;
use super::integer_repair_support::{edit, integer, view, View, INTEGER, NUMBER};
use super::measured_control_repairs::automatic_integers;
use super::pattern_repairs::{close_paren, finditer, group, re, re_m, rstrip, span};
use super::pointer_pair_repairs::declarations;
use super::wave3_m_util::{fullmatch, strip};
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Out = Vec<(&'static str, Text)>;
const IDENT: &str = r"[A-Za-z_]\w*";
const POINTER: &str = "delayed_scaled_pointer";
const GLOBAL: &str = "guard_local_global_address";
const COPY: &str = "post_copy_store_scope";
const STACK: &str = "observed_stack_array_record";
const STRIDE: &str = "relocated_strided_field_views";
const FLOAT: &str = r"(?:f32|float)";

/// `WIDTH`, in its insertion order.
const WIDTH: [(&str, i128); 13] = [
    ("u8", 1), ("s8", 1), ("char", 1), ("u16", 2), ("s16", 2), ("short", 2), ("u32", 4), ("s32", 4), ("int", 4), ("f32", 4),
    ("float", 4), ("f64", 8), ("double", 8),
];

fn types() -> String {
    format!("(?:{})", WIDTH.iter().map(|(k, _)| *k).collect::<Vec<_>>().join("|"))
}

fn width(kind: &[char]) -> i128 {
    let k: String = kind.iter().collect();
    WIDTH.iter().find(|(n, _)| *n == k).map(|(_, w)| *w).unwrap()
}

fn t(x: &str) -> Text {
    x.chars().collect()
}

fn s(x: &[char]) -> String {
    x.iter().collect()
}

fn esc(x: &[char]) -> String {
    s(&escape(x))
}

/// `part.clean[a:b].rstrip()[-1:]` is one of `allowed` (or empty).
fn after(part: &View, upto: usize, allowed: &str) -> bool {
    match rstrip(&part.clean[part.opening + 1..upto.max(part.opening + 1).min(part.clean.len())]).last() {
        None => true,
        Some(c) => allowed.contains(*c),
    }
}

/// `_standard_field_macro(context)`.
fn standard_field_macro(context: &[char]) -> bool {
    let rx = re(&format!(r"#\s*define\s+M2C_FIELD\(\s*({IDENT})\s*,\s*({IDENT})\s*,\s*({IDENT})\s*\)\s+([^\n]+)"));
    let defs = rx.find_all(context);
    if defs.is_empty() {
        return false;
    }
    let ws = re(r"\s+");
    for m in defs {
        let (obj, kind, offset, body) = (s(group(context, &m, 1)), s(group(context, &m, 2)), s(group(context, &m, 3)), group(context, &m, 4));
        let mut allowed: Vec<String> = vec![];
        for byte_type in ["s8", "char"] {
            let address = format!("(({byte_type}*)({obj})+({offset}))");
            allowed.push(format!("(*({kind}){address})"));
            allowed.push(format!("(*({kind})({address}))"));
        }
        if !allowed.contains(&s(&sub(&ws, body, &[]))) {
            return false;
        }
    }
    true
}

/// `_visible(source, name, header, labels=...)`.
fn visible(source: &[char], name: &[char], labels: bool) -> Option<View> {
    let part = view(source, name)?;
    let body = part.body();
    if re(r"\b(?:asm|__asm__|setjmp|longjmp)\b").search(body, 0).is_some() {
        return None;
    }
    if !labels && re(r"\bgoto\b").search(body, 0).is_some() {
        return None;
    }
    Some(part)
}

/// `delayed_pointer(source, name, header, scale)`; `None` for a literal beyond `i128`.
pub fn delayed_pointer(source: &[char], name: &[char], header: &[char], scale: &[i128]) -> Option<Out> {
    let Some(part) = visible(source, name, false) else { return Some(vec![]) };
    let pointers: Vec<(Text, _)> = declarations(&part, true).into_iter().map(|d| (d.name(&part).to_vec(), d)).collect();
    let get = |n: &[char]| pointers.iter().rev().find(|(k, _)| k == n).map(|(_, d)| d);
    let integers = automatic_integers(&part, name);
    let pattern = re(&format!(
        r"({IDENT})\s*=(?!=)\s*(\(?\s*({IDENT})\s*\*\s*({NUMBER})\s*\)?\s*\+\s*({IDENT}))\s*;\s*([^;{{}}]+?\s*=(?!=)\s*(?:{NUMBER}|NULL)\s*;)\s*({IDENT})\s*=(?!=)\s*(\*\s*\1)\s*;"
    ));
    let mut results: Out = vec![];
    for hit in finditer(&pattern, &part.clean, part.opening + 1, part.end.saturating_sub(1)) {
        let c = &part.clean;
        let (pointer, base, index, dest) = (group(c, &hit, 1), group(c, &hit, 5), group(c, &hit, 3), group(c, &hit, 7));
        let hs = hit[0].unwrap();
        let (Some(decl), base_decl) = (get(pointer), get(base)) else { continue };
        if decl.end > hs || !integers.contains(index) || base == pointer || dest == pointer || dest == base || dest == index {
            continue;
        }
        if !scale.is_empty() {
            match integer(group(c, &hit, 4)) {
                Some(v) if scale.contains(&v) => {}
                _ => continue,
            }
        }
        let Some(base_decl) = base_decl else { continue };
        if base_decl.end > hs || fullmatch(&[&cs(r"\s*(?:char|s8|u8)\s*\*\s*")], 0, base_decl.type_(&part)).is_none() {
            continue;
        }
        if !after(&part, hs, ";{}") {
            continue;
        }
        let store = group(c, &hit, 6);
        let eq = store.iter().rposition(|&ch| ch == '=').unwrap();
        let lhs = strip(&store[..eq]);
        let ok = fullmatch(&[&cs(&format!(r"{IDENT}\s*->\s*{IDENT}"))], 0, lhs).is_some()
            || (lhs.starts_with(&['*', '(']) && re(r"\b\w+\s*\(").search(lhs, 0).is_none())
            || fullmatch(&[&cs(&format!(r"M2C_FIELD\(\s*{IDENT}\s*,\s*{}\s*\*\s*,\s*{NUMBER}\s*\)", types()))], 0, lhs).is_some();
        if !ok {
            continue;
        }
        let bad = format!(r"\b(?:{}|{}|{})\b|\+\+|--|\bvolatile\b", s(pointer), s(base), s(index));
        if re(&bad).search(lhs, 0).is_some() {
            continue;
        }
        if lhs.windows(9).any(|w| w == t("M2C_FIELD").as_slice()) {
            let mut ctx = header.to_vec();
            ctx.push('\n');
            ctx.extend_from_slice(c);
            if !standard_field_macro(&ctx) {
                continue;
            }
        }
        let store_start = span(&hit, 6).0;
        let old_end = c[hs..store_start].iter().position(|&ch| ch == ';').map(|p| p + hs + 1)?;
        let (a0, a1) = span(&hit, 2);
        let mut text = t("*((");
        text.extend_from_slice(decl.type_(&part));
        text.extend(t(")("));
        text.extend_from_slice(&source[a0..a1]);
        text.extend(t("))"));
        let assignment = &source[hs..old_end];
        let tail = &c[hit[1].unwrap().min(c.len())..part.end.min(c.len()).max(hit[1].unwrap().min(c.len()))];
        let later = re(&format!(r"\b{}\b", esc(pointer))).search(tail, 0).is_some();
        let (r0, r1) = span(&hit, 8);
        let mut changes = vec![(hs, old_end, vec![]), (r0, r1, text)];
        if later {
            let mut ins = vec![' '];
            ins.extend_from_slice(assignment);
            changes.push((hit[1].unwrap(), hit[1].unwrap(), ins));
        }
        results.push((POINTER, edit(source, &changes)));
        if results.len() == 2 {
            break;
        }
    }
    Some(results)
}

/// `guarded_global_address(source, name, header, symbols)`; `None` for a symbol with a non-word character.
pub fn guarded_global_address(source: &[char], name: &[char], header: &[char], symbols: &[Text]) -> Option<Out> {
    let Some(part) = visible(source, name, false) else { return Some(vec![]) };
    let sp = find(source, name)?;
    let mut decls = blank(header);
    decls.push('\n');
    decls.extend_from_slice(&part.clean[..sp.0]);
    let mut syms: Vec<&Text> = symbols.iter().collect();
    syms.sort();
    let mut results: Out = vec![];
    for symbol in syms {
        if symbol.is_empty() || !symbol.iter().all(|c| c.is_alphanumeric() || *c == '_') {
            return None;
        }
        let sym = s(symbol);
        let typ = re(&format!(r"\bextern\s+({INTEGER})\s+{}\s*;", esc(symbol))).search(&decls, 0);
        let Some(typ) = typ else { continue };
        let region = &part.clean[sp.0..part.end.min(part.clean.len())];
        if re(&format!(r"#\s*define\s+{sym}\b")).search(&decls, 0).is_some()
            || re(&format!(r"\b(?:{}|{INTEGER})\s+\**\s*{sym}\b", types())).search(region, 0).is_some()
        {
            continue;
        }
        let guards = finditer(&re(r"\bif\s*\("), &part.clean, part.opening + 1, part.end.saturating_sub(1));
        for guard in guards {
            let (gs, ge) = (guard[0].unwrap(), guard[1].unwrap());
            if !after(&part, gs, ";{}") {
                continue;
            }
            let Some(end) = close_paren(&part.clean, ge - 1) else { continue };
            let test = &part.clean[ge..end - 1];
            let terms = finditer(&re(&format!(r"(?<![.>\w]){sym}\b")), test, 0, test.len());
            if terms.len() != 1 || re(r"(?:==|!=|<=|>=|<|>)").search(test, 0).is_none() {
                continue;
            }
            if re(r"\w\s*\(|(?<![!=<>])=(?!=)|\+\+|--|[?;,]|\bvolatile\b").search(test, 0).is_some() {
                continue;
            }
            let rest = &part.clean[end.min(part.clean.len())..part.end.min(part.clean.len()).max(end.min(part.clean.len()))];
            let Some(write) = re(&format!(r"\s*\{{\s*({sym})\s*=(?!=)\s*([^;{{}}]+);\s*\}}")).match_at(rest, 0) else { continue };
            if re(&format!(r"\b{sym}\b|\w\s*\(|\+\+|--|[?,]")).search(group(rest, &write, 2), 0).is_some() {
                continue;
            }
            let stop = end + write[1].unwrap();
            let after_write = &part.clean[stop.min(part.clean.len())..];
            if re(r"\s*else\b").match_at(after_write, 0).is_some() {
                continue;
            }
            let pointer = fresh(source, header, "repair_guard_address");
            let field = &terms[0];
            let (l0, l1) = span(&write, 1);
            let mut open = t("{ ");
            open.extend_from_slice(group(&decls, &typ, 1));
            open.extend(t(&format!(" *{pointer} = &{sym}; ")));
            let star = t(&format!("(*{pointer})"));
            results.push((
                GLOBAL,
                edit(source, &[(gs, gs, open), (ge + field[0].unwrap(), ge + field[1].unwrap(), star.clone()), (end + l0, end + l1, star), (stop, stop, t(" }"))]),
            ));
            if results.len() == 2 {
                return Some(results);
            }
        }
    }
    Some(results)
}

/// `post_copy_store(source, name, header, offsets)`.
pub fn post_copy_store(source: &[char], name: &[char], _header: &[char], offsets: &[i128]) -> Option<Out> {
    let Some(part) = visible(source, name, false) else { return Some(vec![]) };
    let store = re(&format!(r"\*\(\s*{FLOAT}\s*\*\s*\)\s*\(\s*({IDENT})\s*\+\s*({NUMBER})\s*\)\s*=(?!=)\s*{IDENT}\s*;"));
    let c = &part.clean;
    let mut edits = vec![];
    for hit in finditer(&store, c, part.opening + 1, part.end.saturating_sub(1)) {
        let Some(offset) = integer(group(c, &hit, 2)) else { continue };
        if !offsets.contains(&offset) {
            continue;
        }
        let ptr = esc(group(c, &hit, 1));
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let previous = &c[(part.opening + 1).max(hs.saturating_sub(650))..hs];
        let following = &c[he..part.end.min(c.len()).max(he)];
        let words_re = re(&format!(r"\*\(\s*(?:volatile\s+)?(?:u32|s32|int)\s*\*\s*\)\s*\(\s*{ptr}\s*\+\s*({NUMBER})\s*\)\s*=(?!=)"));
        let mut words = vec![];
        for m in words_re.find_all(previous) {
            words.push(integer(group(previous, &m, 1))?);
        }
        if words.len() < 3 {
            continue;
        }
        let w = words[words.len() - 3];
        if words[words.len() - 3..] != [w, w + 4, w + 8] {
            continue;
        }
        if !(12..=24).contains(&(offset - w)) {
            continue;
        }
        if re(&format!(r"\s*\*\([^;{{}}]+\)\s*\(\s*{ptr}\s*\+\s*{NUMBER}\s*\)\s*=(?!=)")).match_at(following, 0).is_none() {
            continue;
        }
        let mut text = t("do { ");
        text.extend_from_slice(&source[hs..he]);
        text.extend(t(" } while (0);"));
        edits.push((hs, he, text));
        if edits.len() == 3 {
            break;
        }
    }
    Some(if edits.is_empty() { vec![] } else { vec![(COPY, edit(source, &edits))] })
}

/// `stack_array_record(source, name, header, slots, moved)`.
pub fn stack_array_record(source: &[char], name: &[char], header: &[char], slots: &[i128], moved: &[i128]) -> Option<Out> {
    let Some(part) = visible(source, name, false) else { return Some(vec![]) };
    if moved.len() < 2 {
        return Some(vec![]);
    }
    let c = &part.clean;
    let ty = types();
    let decl = re(&format!(r"({ty})\s+(sp([0-9a-fA-F]+))\s*\[\s*({NUMBER})\s*\]\s*;"));
    let arrays: Vec<Vec<Option<usize>>> = finditer(&decl, c, part.opening + 1, part.end.saturating_sub(1))
        .into_iter()
        .filter(|h| block_path(&part, h[0].unwrap()) == vec![part.opening])
        .collect();
    let mut groups: Vec<Vec<Vec<Option<usize>>>> = vec![];
    for hit in arrays {
        let join = match groups.last() {
            Some(g) => strip(&c[g.last().unwrap()[1].unwrap()..hit[0].unwrap()]).is_empty(),
            None => false,
        };
        if join {
            groups.last_mut().unwrap().push(hit);
        } else {
            groups.push(vec![hit]);
        }
    }
    let mut results: Out = vec![];
    for grp in groups {
        if !(2..=8).contains(&grp.len()) {
            continue;
        }
        let (lo, hi) = (grp[0][0].unwrap(), grp.last().unwrap()[1].unwrap());
        if !after(&part, lo, ";") {
            continue;
        }
        let named: BTreeSet<Text> = grp.iter().map(|h| group(c, h, 2).to_vec()).collect();
        let mut ctx = header.to_vec();
        ctx.push('\n');
        ctx.extend_from_slice(c);
        let defined = re_m(&format!(r"^\s*#\s*define\s+({IDENT})")).find_all(&ctx);
        if named.len() != grp.len() || defined.iter().any(|m| named.contains(group(&ctx, m, 1))) {
            continue;
        }
        let hex = |h: &Vec<Option<usize>>| i128::from_str_radix(&s(group(c, h, 3)), 16).ok();
        let mut ordered = grp.clone();
        let mut keys = vec![];
        for h in &ordered {
            keys.push(hex(h)?);
        }
        let mut idx: Vec<usize> = (0..ordered.len()).collect();
        idx.sort_by_key(|&i| keys[i]);
        ordered = idx.iter().map(|&i| ordered[i].clone()).collect();
        let base = hex(&ordered[0])?;
        let mut fields: Vec<String> = vec![];
        let mut used: BTreeSet<i128> = BTreeSet::new();
        let mut offset = base;
        let align = ordered.iter().map(|h| width(group(c, h, 1))).max().unwrap();
        if base % align != 0 {
            continue;
        }
        let mut broke = false;
        for h in &ordered {
            let (at, kind) = (hex(h)?, group(c, h, 1));
            let count = integer(group(c, h, 4))?;
            if !slots.contains(&at) || at < offset || at - offset > 32 || at % width(kind) != 0 || !(1..=128).contains(&count) {
                broke = true;
                break;
            }
            if at > offset {
                fields.push(format!("unsigned char gap_{:X}[{}];", offset, at - offset));
            }
            fields.push(format!("{} {}[{}];", s(kind), s(group(c, h, 2)), s(group(c, h, 4))));
            for &a in moved {
                if at <= a && a < at + width(kind) * count {
                    used.insert(a);
                }
            }
            offset = at + width(kind) * count;
        }
        if !broke {
            if used.len() < 2 || offset - base > 512 {
                continue;
            }
            let token = fresh(source, header, "repair_stack_record");
            let tail = &c[hi..part.end.saturating_sub(1).max(hi).min(c.len())];
            let mut hit_decl = false;
            for n in &named {
                if re(&format!(r"\b(?:{ty}|struct\s+{IDENT})\s*\**\s*{}\b", s(n))).search(tail, 0).is_some() {
                    hit_decl = true;
                    break;
                }
            }
            if hit_decl {
                continue;
            }
            let alt = named.iter().map(|n| s(n)).collect::<Vec<_>>().join("|");
            let refs = finditer(&re(&format!(r"(?<![.>\w])(?:{alt})\b")), tail, 0, tail.len());
            let mut changes = vec![];
            for r in &refs {
                let mut v = t(&format!("{token}."));
                v.extend_from_slice(&tail[r[0].unwrap()..r[1].unwrap()]);
                changes.push((hi + r[0].unwrap(), hi + r[1].unwrap(), v));
            }
            let all = named.iter().all(|n| changes.iter().any(|(_, _, v)| v.ends_with(&[&['.'][..], n].concat())));
            if all {
                let mut edits = vec![(lo, hi, t(&format!("struct {{ {} }} {token};", fields.join(" "))))];
                edits.extend(changes);
                results.push((STACK, edit(source, &edits)));
            }
            if results.len() == 2 {
                break;
            }
        }
    }
    Some(results)
}

/// `strided_fields(source, name, header, views, minimum_symbols=2)`; `views` is `[(stride, {symbol: width})]`.
pub fn strided_fields(source: &[char], name: &[char], header: &[char], views: &[(i128, Vec<(Text, i128)>)], minimum_symbols: i128) -> Option<Out> {
    let Some(part) = visible(source, name, true) else { return Some(vec![]) };
    let ty = types();
    let direct = re(&format!(
        r"\*\(\s*({ty})\s*\*\s*\)\s*\(\s*({IDENT})\s*\+\s*((\()?\s*{IDENT}(?:\s*\*\s*{NUMBER})?\s*(?(4)\)))\s*\)"
    ));
    let c = &part.clean;
    let stable = automatic_integers(&part, name);
    let sp = find(source, name)?;
    let mut decls = blank(header);
    decls.push('\n');
    decls.extend_from_slice(&c[..sp.0]);
    let mut results: Out = vec![];
    for (stride, widths) in views {
        let mut edits = vec![];
        let mut symbols: BTreeSet<Text> = BTreeSet::new();
        for hit in finditer(&direct, c, part.opening + 1, part.end.saturating_sub(1)) {
            let (typ, symbol) = (group(c, &hit, 1), group(c, &hit, 2));
            let mut expr = strip(group(c, &hit, 3)).to_vec();
            if expr.first() == Some(&'(') && expr.last() == Some(&')') {
                expr = strip(&expr[1..expr.len() - 1]).to_vec();
            }
            let size = width(typ);
            let known = widths.iter().rev().find(|(k, _)| k == symbol).map(|(_, v)| *v);
            if known != Some(size) || *stride <= size || stride % size != 0 {
                continue;
            }
            let sym = s(symbol);
            if re(&format!(r"\bextern\s+(?:char|u8|s8)\s+{sym}\s*\[\s*\]\s*;")).search(&decls, 0).is_none() {
                continue;
            }
            let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
            let (idx, factor): (Text, Text);
            if let Some(p) = fullmatch(&[&cs(&format!(r"({IDENT})\s*\*\s*({NUMBER})"))], 0, &expr) {
                idx = group(&expr, &p, 1).to_vec();
                factor = group(&expr, &p, 2).to_vec();
            } else {
                let before = &c[(part.opening + 1).max(hs.saturating_sub(400))..hs];
                if !stable.contains(&expr) {
                    continue;
                }
                let e = s(&expr);
                let assignments = re(&format!(r"\b{e}\s*=(?!=)\s*({IDENT})\s*\*\s*({NUMBER})\s*;")).find_all(before);
                let Some(last) = assignments.last() else { continue };
                let (m1, m2) = (group(before, last, 1).to_vec(), group(before, last, 2).to_vec());
                let modified = format!(r"\b(?:{e}|{})\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)", s(&m1));
                let pat = format!(r"[{{}}:]|{modified}|(?:\+\+|--)\s*(?:{e}|{})\b", s(&m1));
                if re(&pat).search(&before[last[1].unwrap()..], 0).is_some() {
                    continue;
                }
                idx = m1;
                factor = m2;
            }
            if integer(&factor) != Some(*stride) || !stable.contains(&idx) {
                continue;
            }
            let view_type = format!("struct {{ {} value; unsigned char padding[{}]; }}", s(typ), stride - size);
            let mut rep = t(&format!("(({view_type} *){sym})["));
            rep.extend_from_slice(&idx);
            rep.extend(t("].value"));
            edits.push((hs, he, rep));
            symbols.insert(symbol.to_vec());
            if edits.len() >= 8 {
                break;
            }
        }
        if symbols.len() as i128 >= minimum_symbols {
            results.push((STRIDE, edit(source, &edits)));
        }
        if results.len() == 2 {
            break;
        }
    }
    Some(results)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{int, items, list, s as fs, text, tuple};
    let ints = |x: &str| -> Vec<i128> { items(x).into_iter().map(|v| int(v) as i128).collect() };
    let out = |r: Option<Out>| match r {
        None => "ni".to_string(),
        Some(v) => list(&v, |(f, tx)| tuple(&[fs(&t(f)), fs(tx)])),
    };
    let (src, nm, hd) = (text(a[0]), text(a[1]), text(a[2]));
    match name {
        "measured_storage_repairs.delayed_pointer" => Some(out(delayed_pointer(&src, &nm, &hd, &ints(a[3])))),
        "measured_storage_repairs.guarded_global_address" => {
            let syms: Vec<Text> = items(a[3]).into_iter().map(text).collect();
            Some(out(guarded_global_address(&src, &nm, &hd, &syms)))
        }
        "measured_storage_repairs.post_copy_store" => Some(out(post_copy_store(&src, &nm, &hd, &ints(a[3])))),
        "measured_storage_repairs.stack_array_record" => Some(out(stack_array_record(&src, &nm, &hd, &ints(a[3]), &ints(a[4])))),
        "measured_storage_repairs.strided_fields" => {
            let views: Vec<(i128, Vec<(Text, i128)>)> = items(a[3])
                .into_iter()
                .map(|v| {
                    let p = items(v);
                    let w = items(p[1]).into_iter().map(|kv| { let q = items(kv); (text(q[0]), int(q[1]) as i128) }).collect();
                    (int(p[0]) as i128, w)
                })
                .collect();
            Some(out(strided_fields(&src, &nm, &hd, &views, int(a[4]) as i128)))
        }
        _ => None,
    }
}
