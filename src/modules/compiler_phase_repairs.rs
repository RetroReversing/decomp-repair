//! compiler_phase_repairs.py: bounded, guarded source phases for legacy register allocation and scheduling.
//!
//! A hub-like module: the five families each have a public function with the Python name, and [`variants`] concatenates them.
//! Public API (Python names; `arch` is `Option<&[char]>`, `None` for Python's `None`):
//! * [`facts`]`(source, name, header, arch) -> Option<View>`: the shared preconditions (the view, or `None`);
//! * [`fresh`]`(source, header, stem)`: a stem no text uses;
//! * [`loop_snapshots`], [`scalar_stages`], [`address_snapshots`], [`pointer_operands`], [`constant_snapshots`]
//!   `(source, name, header, arch) -> Result<Vec<(family, text)>, Bail>`;
//! * [`byte_arrays`]`(part, header, arch)`; [`variants`]; [`FAMILIES`], [`LIMIT`].
//! `Err(Bail)` (answered `ni`): a flow nested beyond `local_flow::MAX_DEPTH`. Python's `lru_cache` on `facts` is not ported.
use super::call_lifetime_repairs::block_path;
use super::equal_value_flow::macros_safe;
use super::integer_abi;
use super::integer_repair_support::{edit, integer, locals_for, view, Decl, View, IDENT, NUMBER};
use super::local_flow::analyze_checked;
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, rstrip};
use super::pointer_pair_repairs::qualified_types;
use super::wave21a_util::{dedup, encode, esc, st, Bail, Text};
use super::wave24a_util::fullmatch;
use super::cs;
use std::collections::BTreeSet;

pub const FAMILIES: [&str; 5] =
    ["loop_test_snapshot", "staged_scalar_arithmetic", "unscaled_address_snapshot", "byte_pointer_operand_order", "loop_constant_snapshot"];
/// Per family; the shared search owns the compile/time budget.
pub const LIMIT: usize = 4;

type Out = Vec<(&'static str, Text)>;
type Edits = Vec<(usize, usize, Text)>;

fn join(a: &[char], b: &[char]) -> Text {
    let mut t = a.to_vec();
    t.push('\n');
    t.extend_from_slice(b);
    t
}

fn idents(t: &[char]) -> BTreeSet<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn arch_ok(arch: Option<&[char]>) -> bool {
    arch.map_or(false, |a| integer_abi::ARCHES.iter().any(|k| cs(k) == a))
}

/// `facts(source, name, header, arch)`: the function's view when the shared preconditions hold.
pub fn facts(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Option<View> {
    let part = view(source, name)?;
    let context = join(source, header);
    if !arch_ok(arch)
        || source.len() + header.len() > 150000
        || re(r"\b(?:_Atomic|asm|__asm__|setjmp|longjmp|typeof|__typeof__|_Generic|__LINE__|__FILE__|__COUNTER__)\b").search(&context, 0).is_some()
    {
        return None;
    }
    let names: Vec<Text> = locals_for(&part).iter().map(|d| d.name(&part).to_vec()).collect();
    if !macros_safe(source, header, part.body(), &names) {
        return None;
    }
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    if ["unsigned", "char", "int"].iter().any(|k| macros.contains(&cs(k))) {
        return None;
    }
    let words = idents(part.body());
    let builtin: BTreeSet<Text> =
        "volatile const unsigned signed char short int long float double void u8 u16 u32 s8 s16 s32 f32 f64 typedef extern static struct"
            .split(' ')
            .map(cs)
            .collect();
    if qualified_types(&context).intersection(&words).next().is_some() || re(r"\bvolatile\b").search(part.body(), 0).is_some() {
        return None;
    }
    for m in re(r"\bvolatile\b[^;{}]*;").find_all(&context) {
        let used = idents(&context[m[0].unwrap()..m[1].unwrap()]);
        let extra: BTreeSet<Text> = used.difference(&builtin).cloned().collect();
        if extra.intersection(&words).next().is_some() {
            return None;
        }
    }
    Some(part)
}

/// `fresh(source, header, stem)`: `stem` with underscores appended until no word of the text equals it.
pub fn fresh(source: &[char], header: &[char], stem: &str) -> String {
    let mut stem = stem.to_string();
    let text = join(source, header);
    while re(&format!(r"\b{stem}\b")).search(&text, 0).is_some() {
        stem.push('_');
    }
    stem
}

fn scalar(spelling: &[char], context: &[char], arch: Option<&[char]>) -> Option<(u32, bool)> {
    integer_abi::scalar(spelling, context, arch, &[])
}

/// `part.clean[:pos].rstrip()[-1:] in {';', '{', '}'}`.
fn after_boundary(clean: &[char], pos: usize) -> bool {
    matches!(rstrip(&clean[..pos.min(clean.len())]).last(), Some(';' | '{' | '}'))
}

fn top_level(part: &View, d: &Decl) -> bool {
    block_path(part, d.start) == vec![part.opening]
}

/// `loop_snapshots(source, name, header, arch)`: reuse only top-level locals whose incoming values are dead on every latch edge.
pub fn loop_snapshots(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Result<Out, Bail> {
    let Some(part) = facts(source, name, header, arch) else { return Ok(vec![]) };
    let Some(flow) = analyze_checked(source, name, None, false)? else { return Ok(vec![]) };
    let declarations: Vec<&Decl> = flow.locals.iter().filter(|d| top_level(&part, d)).collect();
    let context = join(source, header);
    let mut out: Out = vec![];
    let plain = re(&format!(r"[^\w\s()&|^~<>!0-9]|&&|\|\||{IDENT}\s*\("));
    for hit in re(r"\bwhile\s*\(").find_all(part.body()) {
        let opening = part.opening + hit[1].unwrap();
        let stop = close_paren(&part.clean, opening).filter(|&s| s != 0);
        let node = flow.nodes.iter().find(|n| n.start <= opening + 1 && opening + 1 < n.end);
        let (Some(stop), Some(node)) = (stop, node) else { continue };
        if node.start != opening + 1 || node.end != stop - 1 {
            continue;
        }
        let text = &part.clean[node.start..node.end];
        if plain.search(text, 0).is_some() {
            continue;
        }
        for counter in &declarations {
            let var = counter.name(&part).to_vec();
            let word = re(&format!(r"\b{}\b", esc(&var)));
            if word.find_all(text).len() != 1 {
                continue;
            }
            let kind = scalar(counter.type_(&part), &context, arch);
            let Some(kind) = kind.filter(|k| k.0 == 32) else { continue };
            let last_use = |d: &Decl| flow.nodes.iter().filter(|n| n.uses.contains(d.name(&part)) && n.start < node.start).map(|n| n.start).max();
            let mut donors: Vec<&Decl> = declarations
                .iter()
                .copied()
                .filter(|d| {
                    d.name(&part) != var.as_slice()
                        && d.end < node.start
                        && !node.live.contains(d.name(&part))
                        && scalar(d.type_(&part), &context, arch) == Some(kind)
                        && last_use(d).is_some()
                })
                .collect();
            donors.sort_by(|a, b| last_use(b).cmp(&last_use(a)));
            let m = word.search(text, 0).unwrap();
            let (a, b) = (node.start + m[0].unwrap(), node.start + m[1].unwrap());
            let top: Vec<&Decl> = donors.iter().take(3).copied().collect();
            let mut groups: Vec<Vec<&Decl>> = top.iter().map(|d| vec![*d]).collect();
            for i in 0..top.len() {
                for j in i + 1..top.len() {
                    groups.push(vec![top[i], top[j]]);
                }
            }
            for group in groups {
                let mut parts: Vec<String> = group.iter().map(|d| st(d.name(&part))).collect();
                parts.push(st(&var));
                let expression = format!("({})", parts.join(" = "));
                out.push((FAMILIES[0], edit(source, &[(a, b, cs(&expression))])));
            }
        }
    }
    let mut out = dedup(out);
    out.truncate(LIMIT);
    Ok(out)
}

fn decl_map(part: &View) -> Vec<(Text, Decl)> {
    let mut v: Vec<(Text, Decl)> = vec![];
    for d in locals_for(part) {
        let n = d.name(part).to_vec();
        match v.iter_mut().find(|e| e.0 == n) {
            Some(e) => e.1 = d,
            None => v.push((n, d)),
        }
    }
    v
}

fn get<'a>(m: &'a [(Text, Decl)], n: &[char]) -> Option<&'a Decl> {
    m.iter().find(|e| e.0 == n).map(|e| &e.1)
}

fn in_scope(part: &View, pos: usize, ds: &[&Decl]) -> bool {
    let scope = block_path(part, pos);
    !ds.iter().any(|d| {
        let own = block_path(part, d.start);
        d.end > pos || scope[..own.len().min(scope.len())] != own[..] || own.len() > scope.len()
    })
}

/// `scalar_stages(source, name, header, arch)`: split a homogeneous 32-bit multiply/add without a new conversion.
pub fn scalar_stages(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Result<Out, Bail> {
    let Some(part) = facts(source, name, header, arch) else { return Ok(vec![]) };
    let declarations = decl_map(&part);
    let context = join(source, header);
    let mut out: Out = vec![];
    let pattern = re(&format!(
        r"\b({IDENT})\s*=\s*\(\s*({IDENT})\s*\*\s*({NUMBER})\s*\)\s*([+|])\s*({IDENT})\s*;"
    ));
    let clean = &part.clean;
    for hit in finditer(&pattern, clean, part.opening + 1, part.end - 1) {
        let (dn, ln, scale, op, rn) = (group(clean, &hit, 1), group(clean, &hit, 2), group(clean, &hit, 3), group(clean, &hit, 4), group(clean, &hit, 5));
        let (Some(dst), Some(left), Some(right)) = (get(&declarations, dn), get(&declarations, ln), get(&declarations, rn)) else { continue };
        if dn == rn || !after_boundary(clean, hit[0].unwrap()) {
            continue;
        }
        let kinds: Vec<Option<(u32, bool)>> = [dst, left, right].iter().map(|d| scalar(d.type_(&part), &context, arch)).collect();
        let Some(k0) = kinds[0].filter(|k| k.0 == 32) else { continue };
        if kinds.iter().any(|k| *k != Some(k0)) || scale.iter().any(|c| "uUlL".contains(*c)) {
            continue;
        }
        let ok = integer(scale).map_or(false, |v| 0 < v && v < 0x80000000);
        if !ok || !in_scope(&part, hit[0].unwrap(), &[dst, left, right]) {
            continue;
        }
        for boundary in [' ', '\n'] {
            let (d, l, s, o, r) = (st(dn), st(ln), st(scale), st(op), st(rn));
            let replacement = format!("{d} = {l} * {s};{boundary}{d} = {d} {o} {r};");
            out.push((FAMILIES[1], edit(source, &[(hit[0].unwrap(), hit[1].unwrap(), cs(&replacement))])));
        }
    }
    let conv = re(&format!(r"\b({IDENT})\s*=(?!=)\s*([^;{{}}]+);"));
    let num = format!("{NUMBER}");
    let cast_re = re(r"\(\s*([^()]+)\s*\)");
    let call_re = re(&format!(r"\b({IDENT})\s*\("));
    for hit in finditer(&conv, clean, part.opening + 1, part.end - 1) {
        let dn = group(clean, &hit, 1);
        let Some(d) = get(&declarations, dn) else { continue };
        if !after_boundary(clean, hit[0].unwrap()) {
            continue;
        }
        if !matches!(scalar(d.type_(&part), &context, arch), Some((32, true)) | Some((32, false))) {
            continue;
        }
        let mut rhs = super::csource::strip(group(clean, &hit, 2)).to_vec();
        while rhs.first() == Some(&'(') && close_paren(&rhs, 0) == Some(rhs.len()) {
            rhs = super::csource::strip(&rhs[1..rhs.len() - 1]).to_vec();
        }
        let mut depth = 0i64;
        let mut cut = None;
        for (i, &ch) in rhs.iter().enumerate() {
            depth += (ch == '(') as i64 - (ch == ')') as i64;
            if ch == '|' && depth == 0 {
                cut = Some(i);
                break;
            }
        }
        let Some(cut) = cut else { continue };
        let tail = super::csource::strip(&rhs[cut + 1..]).to_vec();
        if fullmatch(&num, &tail).is_none() {
            continue;
        }
        let mut left = super::csource::strip(&rhs[..cut]).to_vec();
        while left.first() == Some(&'(') && close_paren(&left, 0) == Some(left.len()) {
            left = super::csource::strip(&left[1..left.len() - 1]).to_vec();
        }
        let Some(cast) = cast_re.match_at(&left, 0) else { continue };
        let spelled = super::csource::strip(group(&left, &cast, 1)).to_vec();
        if !matches!(scalar(&spelled, &context, arch), Some((32, true)) | Some((32, false))) {
            continue;
        }
        let expression = &left[cast[1].unwrap()..];
        let trimmed: Text = {
            let s = super::csource::strip(expression);
            let a = s.iter().position(|c| !"() ".contains(*c)).unwrap_or(s.len());
            let b = s.iter().rposition(|c| !"() ".contains(*c)).map_or(a, |p| p + 1);
            s[a..b].to_vec()
        };
        if trimmed == dn {
            continue;
        }
        if re(r"[,;{}=?:]|\+\+|--").search(expression, 0).is_some() {
            continue;
        }
        let allowed = ["s32", "u32", "int", "unsigned", "signed"];
        if call_re.find_all(expression).iter().any(|m| !allowed.iter().any(|a| cs(a) == group(expression, m, 1))) {
            continue;
        }
        for boundary in [' ', '\n'] {
            let (dd, lft, tl) = (st(dn), st(super::csource::strip(&rhs[..cut])), st(&tail));
            let replacement = format!("{dd} = {lft};{boundary}{dd} = {dd} | {tl};");
            out.push((FAMILIES[1], edit(source, &[(hit[0].unwrap(), hit[1].unwrap(), cs(&replacement))])));
        }
    }
    let mut out = dedup(out);
    out.truncate(LIMIT);
    Ok(out)
}

/// `byte_arrays(part, header='', arch='mips')`: ordinary byte array declarations; no pointer-valued global reads.
pub fn byte_arrays(part: &View, header: &[char], arch: Option<&[char]>) -> BTreeSet<Text> {
    let context = join(&part.source, header);
    let pat = re(&format!(r"\b(?:extern\s+)?(u8|unsigned\s+char|char)\s+({IDENT})\s*\[\s*(?:\d+)?\s*\]\s*;"));
    let mut out = BTreeSet::new();
    for m in pat.find_all(&part.clean) {
        if m[0].unwrap() < part.opening {
            let ty = group(&part.clean, &m, 1);
            if ty == cs("char").as_slice() || scalar(ty, &context, arch) == Some((8, false)) {
                out.insert(group(&part.clean, &m, 2).to_vec());
            }
        }
    }
    out
}

fn is_mips(arch: Option<&[char]>) -> bool {
    arch == Some(cs("mips").as_slice())
}

/// `address_snapshots(source, name, header, arch)`.
pub fn address_snapshots(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Result<Out, Bail> {
    let Some(part) = facts(source, name, header, arch) else { return Ok(vec![]) };
    if !is_mips(arch) {
        return Ok(vec![]);
    }
    let declarations = decl_map(&part);
    let arrays = byte_arrays(&part, header, arch);
    let context = join(source, header);
    let mut out: Out = vec![];
    let pattern = re(&format!(
        r"\b({IDENT})\s*=\s*\(\s*({IDENT})\s*\*\s*\)\s*\(\s*\(\s*({IDENT})\s*\+\s*({NUMBER})\s*\)\s*\+\s*\(\s*\(\s*({IDENT})\s*\+\s*({IDENT})\s*\)\s*\*\s*([1248])\s*\)\s*\)\s*;"
    ));
    let clean = &part.clean;
    for hit in finditer(&pattern, clean, part.opening + 1, part.end - 1) {
        let g = |k: usize| group(clean, &hit, k);
        let (dst, ty, base, offset, an, bn, scale) = (g(1), g(2), g(3), g(4), g(5), g(6), g(7));
        let (Some(a), Some(b)) = (get(&declarations, an), get(&declarations, bn)) else { continue };
        if !arrays.contains(base) || !after_boundary(clean, hit[0].unwrap()) {
            continue;
        }
        let d = esc(dst);
        let pointers = re(&format!(r"\b{IDENT}\s*\*\s*{d}\s*;")).find_all(part.body()).len();
        if pointers != 1 || re(&format!(r"(?&)\s*{d}\b")).search(part.body(), 0).is_some() {
            continue;
        }
        let (Some(kind), Some(other)) = (scalar(a.type_(&part), &context, arch), scalar(b.type_(&part), &context, arch)) else { continue };
        if kind.0 != 32 || other.0 != 32 {
            continue;
        }
        if !in_scope(&part, hit[0].unwrap(), &[a, b]) {
            continue;
        }
        let index = fresh(source, header, "__repair_unscaled_index");
        let table = fresh(source, header, "__repair_byte_table");
        let index_type = if kind.1 && other.1 { "int" } else { "unsigned int" };
        let (dst, ty, base, offset, an, bn, scale) = (st(dst), st(ty), st(base), st(offset), st(an), st(bn), st(scale));
        let replacement = format!(
            "{{ {index_type} {index}; unsigned char *{table};\n{index} = {an} + {bn};\n{table} = (unsigned char *)({base} + {offset});\n{dst} = ({ty} *)({table} + {index} * {scale}); }}"
        );
        out.push((FAMILIES[2], edit(source, &[(hit[0].unwrap(), hit[1].unwrap(), cs(&replacement))])));
    }
    out.truncate(LIMIT);
    Ok(out)
}

/// `pointer_operands(source, name, header, arch)`.
pub fn pointer_operands(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Result<Out, Bail> {
    let Some(part) = facts(source, name, header, arch) else { return Ok(vec![]) };
    if !is_mips(arch) {
        return Ok(vec![]);
    }
    let declarations = decl_map(&part);
    let context = join(source, header);
    let mut pointers: BTreeSet<Text> = BTreeSet::new();
    for m in re(&format!(r"\b(u8|unsigned\s+char|char)\s*\*\s*({IDENT})\s*;")).find_all(part.body()) {
        let ty = group(part.body(), &m, 1);
        if ty == cs("char").as_slice() || scalar(ty, &context, arch) == Some((8, false)) {
            pointers.insert(group(part.body(), &m, 2).to_vec());
        }
    }
    pointers.retain(|p| re(&format!(r"\b{IDENT}\s*\*\s*{}\s*[;=,]", esc(p))).find_all(part.body()).len() == 1);
    let pattern = re(&format!(r"\b({IDENT})\s*=\s*\(\s*({IDENT})\s*\*\s*\)\s*\(\s*({IDENT})\s*\+\s*({IDENT})\s*\)\s*;"));
    let clean = &part.clean;
    let mut out: Out = vec![];
    for hit in finditer(&pattern, clean, part.opening + 1, part.end - 1) {
        let (dst, ty, base, index) = (group(clean, &hit, 1), group(clean, &hit, 2), group(clean, &hit, 3), group(clean, &hit, 4));
        let kind = get(&declarations, index).and_then(|d| scalar(d.type_(&part), &context, arch));
        let Some(kind) = kind else { continue };
        if !pointers.contains(base) || kind.0 > 32 || dst == base || !after_boundary(clean, hit[0].unwrap()) {
            continue;
        }
        let replacement = format!("{} = ({} *)((unsigned int){} + (unsigned int){});", st(dst), st(ty), st(index), st(base));
        out.push((FAMILIES[3], edit(source, &[(hit[0].unwrap(), hit[1].unwrap(), cs(&replacement))])));
    }
    out.truncate(LIMIT);
    Ok(out)
}

/// `constant_snapshots(source, name, header, arch)`.
pub fn constant_snapshots(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Result<Out, Bail> {
    let Some(part) = facts(source, name, header, arch) else { return Ok(vec![]) };
    let Some(flow) = analyze_checked(source, name, None, false)? else { return Ok(vec![]) };
    let arrays = byte_arrays(&part, header, arch);
    let joined = join(source, header);
    let qualified = qualified_types(&joined);
    let mut constants: Vec<(Text, Text)> = vec![];
    for m in re(&format!(r"\b(?:extern\s+)?const\s+(double|float|f32|f64)\s+({IDENT})\s*;")).find_all(&joined) {
        let ty = group(&joined, &m, 1).to_vec();
        if !qualified.contains(&ty) {
            let n = group(&joined, &m, 2).to_vec();
            match constants.iter_mut().find(|c| c.0 == n) {
                Some(c) => c.1 = ty,
                None => constants.push((n, ty)),
            }
        }
    }
    constants.sort();
    let clean = &part.clean;
    let mut out: Out = vec![];
    let mut loops: Vec<(usize, usize, usize)> = vec![];
    for hit in re(r"\bdo\s*\{").find_all(part.body()) {
        let start = part.opening + 1 + hit[0].unwrap();
        let opening = part.opening + hit[1].unwrap();
        if let Some(end) = close(clean, opening, '{', '}').filter(|&e| e != 0) {
            loops.push((start, opening + 1, end - 1));
        }
    }
    for (label, index) in &flow.labels {
        let jumps: Vec<&super::local_flow::Node> = flow.gotos.iter().filter(|(_, k)| k == label).map(|(i, _)| &flow.nodes[*i]).collect();
        if jumps.len() == 1 && jumps[0].start > flow.nodes[*index].end {
            loops.push((flow.nodes[*index].start, flow.nodes[*index].end, jumps[0].start));
        }
    }
    let assign = format!(r"\s*{IDENT}\s*=(?!=)[^;{{}}]+;\s*");
    let mut vars: Vec<(Text, bool)> = arrays.iter().map(|a| (a.clone(), true)).collect();
    vars.extend(constants.iter().map(|c| (c.0.clone(), arrays.contains(&c.0))));
    for &(start, a, b) in loops.iter().take(2) {
        if block_path(&part, start) != vec![part.opening] {
            continue;
        }
        for (var, is_array) in &vars {
            let v = esc(var);
            let region = &clean[a..b];
            let hits = re(&format!(r"\b{v}\b")).find_all(region);
            if hits.len() < 2 || re(&format!(r"\bsizeof\b|(?&)\s*{v}\b")).search(region, 0).is_some() {
                continue;
            }
            if re(&format!(r"\b{IDENT}\s+\**\s*{v}\s*(?=[;=,\[])")).search(part.body(), 0).is_some() {
                continue;
            }
            if *is_array {
                let follow = re(r"\s*(?:[+\[]|-(?!>))");
                if hits.iter().any(|h| follow.match_at(&clean[a + h[1].unwrap()..], 0).is_none()) {
                    continue;
                }
            }
            let token = fresh(source, header, "__repair_loop_constant");
            let kind: String = if *is_array {
                let c = re(&format!(r"\bchar\s+{v}\s*\[")).search(clean, 0).is_some();
                format!("{} *", if c { "char" } else { "unsigned char" })
            } else {
                st(&constants.iter().find(|c| c.0 == *var).unwrap().1)
            };
            let mut changes: Edits = vec![(part.opening + 1, part.opening + 1, cs(&format!("\n{kind} {token};\n")))];
            changes.extend(hits.iter().map(|h| (a + h[0].unwrap(), a + h[1].unwrap(), cs(&token))));
            let mut positions = vec![start];
            let mut earlier: Vec<usize> = flow
                .nodes
                .iter()
                .filter(|n| n.end <= start && block_path(&part, n.start) == vec![part.opening] && fullmatch(&assign, &clean[n.start..n.end]).is_some())
                .map(|n| n.start)
                .collect();
            earlier.sort();
            if !earlier.is_empty() {
                positions.push(earlier[earlier.len() - 5.min(earlier.len())]);
            }
            for pos in dedup(positions) {
                let mut c = changes.clone();
                c.push((pos, pos, cs(&format!("{token} = {};\n", st(var)))));
                out.push((FAMILIES[4], edit(source, &c)));
                if out.len() >= LIMIT {
                    return Ok(out);
                }
            }
        }
    }
    Ok(out)
}

/// `variants(source, name, header='', arch=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Result<Out, Bail> {
    let mut out = loop_snapshots(source, name, header, arch)?;
    out.extend(scalar_stages(source, name, header, arch)?);
    out.extend(address_snapshots(source, name, header, arch)?);
    out.extend(pointer_operands(source, name, header, arch)?);
    out.extend(constant_snapshots(source, name, header, arch)?);
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    let f: fn(&[char], &[char], &[char], Option<&[char]>) -> Result<Out, Bail> = match name {
        "compiler_phase_repairs.variants" => variants,
        "compiler_phase_repairs.loop_snapshots" => loop_snapshots,
        "compiler_phase_repairs.scalar_stages" => scalar_stages,
        "compiler_phase_repairs.address_snapshots" => address_snapshots,
        "compiler_phase_repairs.pointer_operands" => pointer_operands,
        "compiler_phase_repairs.constant_snapshots" => constant_snapshots,
        "compiler_phase_repairs.facts" => {
            if a.len() != 4 || a[0] == "none" || a[1] == "none" || a[2] == "none" {
                return Some("ni".into());
            }
            let arch = if a[3] == "none" { None } else { Some(text(a[3])) };
            return Some(if facts(&text(a[0]), &text(a[1]), &text(a[2]), arch.as_deref()).is_some() { "b:1" } else { "b:0" }.into());
        }
        _ => return None,
    };
    if a.len() < 2 || a.len() > 4 || a.iter().take(3).any(|x| *x == "none") {
        return Some("ni".into());
    }
    let header = if a.len() >= 3 { text(a[2]) } else { vec![] };
    let arch = if a.len() == 4 && a[3] != "none" { Some(text(a[3])) } else { None };
    Some(match f(&text(a[0]), &text(a[1]), &header, arch.as_deref()) {
        Ok(r) => encode(&r),
        Err(_) => "ni".into(),
    })
}
