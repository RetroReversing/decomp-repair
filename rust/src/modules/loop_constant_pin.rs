//! Three rewrites around a loop whose body stores one literal colour many times (SN64 GCC 2.8.1, a 544-instruction
//! vertex-strip builder, 495 -> 0 with all three, each worse alone in some orders):
//!
//! - `loop_top_constant_fence`: the body sets a local to a literal part-way down (`value = 0xFF;`) and stores the same
//!   literal earlier (`v->cn[0] = 0xFF;`). A literal store alone is hoisted by loop.c into a pseudo of its own that
//!   loses its register to the cursor givs; the local set twice (here and at its old place) stays block-local. Setting
//!   it first, inside `do { } while (0);` (whose loop notes make the first scheduler keep it first), and storing the local
//!   in the earlier stores, lets reorg skip the `li` at the loop label: the target's one `li` in the preheader.
//! - `literal_store_member_order`: `x = 0; p->a[1] = x;` inside a run of `p->a[i] = ..;` stores, with `x` written again
//!   before any read: the literal store, put back among its siblings in index order (the second scheduler keeps that
//!   order for the last stores of a block).
//! - `call_guarded_do_while`: `b = f(..); for (i = k = 0; i < n; i++) { .. }` as `t = f(..); i = k = 0; b = t;
//!   if (n > 0) { do { .. } while (++i < n); }` with `t` a local written later: the copy of the call's result is then
//!   emitted after the counters' set, so reorg puts it, not the counter copy, in the guard's delay slot.
use super::integer_repair_support::{edit, locals_for, view, View};
use super::pattern_repairs::{close, re};
use super::{cs, RustRepairMeta};

const FENCE: &str = "loop_top_constant_fence";
const ORDER: &str = "literal_store_member_order";
const GUARD: &str = "call_guarded_do_while";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_constant_pin",
    families: &[FENCE, ORDER, GUARD],
    needs: &["source", "name"],
    order: 171,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn text(t: &[char]) -> String {
    t.iter().collect()
}

/// The top-level statements of the block `clean[start..end]` (the text between a `{` and its `}`), as spans. A
/// statement that opens braces runs to their close (and on through `else` / `while (..);`).
fn statements(clean: &[char], start: usize, end: usize) -> Option<Vec<(usize, usize)>> {
    let mut out = vec![];
    let mut at = start;
    while at < end {
        while at < end && clean[at].is_whitespace() {
            at += 1;
        }
        if at >= end {
            break;
        }
        let first = at;
        loop {
            if at >= end {
                return None;
            }
            match clean[at] {
                '(' => at = close(clean, at, '(', ')')?,
                '{' => {
                    at = close(clean, at, '{', '}')?;
                    // `} else ..` and `} while (..);` continue the statement
                    let mut next = at;
                    while next < end && clean[next].is_whitespace() {
                        next += 1;
                    }
                    let rest = text(&clean[next..end.min(next + 6)]);
                    if rest.starts_with("else") || rest.starts_with("while") {
                        at = next;
                        continue;
                    }
                    break;
                }
                ';' => {
                    at += 1;
                    break;
                }
                _ => at += 1,
            }
        }
        out.push((first, at));
    }
    Some(out)
}

const KEYWORDS: &[&str] = &[
    "return", "if", "else", "for", "while", "do", "switch", "goto", "break", "continue", "case", "default", "sizeof",
];

/// `T *name = E;` / `T name;` at the head of a block: (name, initialiser span) when it declares one object.
fn declaration(clean: &[char], s: usize, e: usize) -> Option<(String, Option<(usize, usize)>)> {
    let found = re(r"^(?:(?:const|volatile|unsigned|signed|struct|union)\s+)*([A-Za-z_]\w*)\s*\**\s*([A-Za-z_]\w*)\s*(=)?")
        .match_at(&clean[s..e], 0)?;
    let ty = text(&clean[s + found[2]?..s + found[3]?]);
    if KEYWORDS.contains(&ty.as_str()) {
        return None;
    }
    let between = &clean[s + found[3]?..s + found[4]?];
    if !between.iter().any(|c| c.is_whitespace() || *c == '*') {
        return None;
    }
    let name = text(&clean[s + found[4]?..s + found[5]?]);
    if clean[s..e].contains(&',') && found[6].is_none() {
        return None;
    }
    let init = found[6].map(|eq| (s + eq + 1, e - 1));
    Some((name, init))
}

fn integer_literal(t: &str) -> Option<i64> {
    let t = t.trim().trim_end_matches(|c| matches!(c, 'u' | 'U' | 'l' | 'L'));
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).ok()
    } else {
        t.parse().ok()
    }
}

/// `lhs = rhs;` split at its one plain `=`.
fn assignment(clean: &[char], s: usize, e: usize) -> Option<(String, String)> {
    let st = text(&clean[s..e]);
    let st = st.trim().strip_suffix(';')?.to_string();
    let bytes: Vec<char> = st.chars().collect();
    let mut at = None;
    for i in 0..bytes.len() {
        if bytes[i] == '='
            && (i == 0 || !"=!<>+-*/%&|^".contains(bytes[i - 1]))
            && bytes.get(i + 1) != Some(&'=')
        {
            if at.is_some() {
                return None;
            }
            at = Some(i);
        }
    }
    let at = at?;
    Some((text(&bytes[..at]).trim().to_string(), text(&bytes[at + 1..]).trim().to_string()))
}

fn mentions(t: &str, name: &str) -> bool {
    re(&format!(r"\b{name}\b")).search(&cs(t), 0).is_some()
}

fn jumps(t: &[char]) -> bool {
    re(r"\b(?:goto|continue|break|return|asm|__asm__|volatile|switch|case)\b|:")
        .search(t, 0)
        .is_some()
}

/// Each `for (..) {` in the body: (header open paren, block `{`, block end just past `}`).
fn for_loops(part: &View) -> Vec<(usize, usize, usize)> {
    let clean = &part.clean;
    let mut out = vec![];
    for hit in re(r"\bfor\s*\(").find_all(part.body()) {
        let paren = part.opening + 1 + hit[1].unwrap() - 1;
        let Some(after) = close(clean, paren, '(', ')') else { continue };
        let mut brace = after;
        while brace < part.end && clean[brace].is_whitespace() {
            brace += 1;
        }
        if clean.get(brace) != Some(&'{') {
            continue;
        }
        if let Some(end) = close(clean, brace, '{', '}') {
            out.push((paren, brace, end));
        }
    }
    out
}

fn fence_variants(part: &View, source: &[char]) -> Vec<(Text, Text)> {
    let clean = &part.clean;
    let locals: Vec<String> = locals_for(part).iter().map(|d| text(d.name(part))).collect();
    let mut output = vec![];
    for (_, brace, end) in for_loops(part) {
        let Some(list) = statements(clean, brace + 1, end - 1) else { continue };
        let head = list.iter().take_while(|&&(s, e)| declaration(clean, s, e).is_some()).count();
        if head == list.len() || jumps(&clean[brace..end]) {
            continue;
        }
        for (index, &(s, e)) in list.iter().enumerate().skip(head + 1) {
            let Some((name, value)) = assignment(clean, s, e) else { continue };
            let Some(number) = integer_literal(&value) else { continue };
            if !locals.contains(&name) || number == 0 {
                continue;
            }
            // the local is not read (or written) before its set in the body
            let before: String = text(&clean[list[head].0..s]);
            if mentions(&before, &name) {
                continue;
            }
            // earlier stores of the same literal into a member or element
            let earlier: Vec<(usize, usize)> = list[head..index]
                .iter()
                .filter(|&&(a, b)| {
                    assignment(clean, a, b).is_some_and(|(left, right)| {
                        (left.contains("->") || left.contains('[') || left.contains('.'))
                            && integer_literal(&right) == Some(number)
                    })
                })
                .copied()
                .collect();
            if earlier.is_empty() {
                continue;
            }
            // split initialised declarations: their initialisers run after the fence, in order
            let mut edits: Vec<(usize, usize, Text)> = vec![];
            let mut moved = String::new();
            for &(a, b) in &list[..head] {
                let Some((declared, Some((i0, i1)))) = declaration(clean, a, b) else { continue };
                let init: String = text(&source[i0..i1]).trim().to_string();
                let eq = (a..i0).rev().find(|&p| clean[p] == '=').unwrap_or(i0 - 1);
                let mut keep = eq;
                while keep > a && clean[keep - 1].is_whitespace() {
                    keep -= 1;
                }
                edits.push((keep, b, cs(";")));
                moved.push_str(&format!("\n        {declared} = {init};"));
            }
            let indent = "        ";
            let anchor = list[head - 1].1;
            let fence = format!("\n{indent}do {{ {name} = {value}; }} while (0);{moved}");
            let anchor = if head == 0 { brace + 1 } else { anchor };
            edits.push((anchor, anchor, cs(&fence)));
            for &(a, b) in &earlier {
                let eq = (a..b).find(|&p| clean[p] == '=' && clean.get(p + 1) != Some(&'=')).unwrap();
                edits.push((eq + 1, b - 1, cs(&format!(" {name}"))));
            }
            output.push((cs(FENCE), edit(source, &edits)));
        }
    }
    output
}

/// `base->member[index]` of an lvalue: (base and member, index).
fn element(left: &str) -> Option<(String, i64)> {
    let open = left.rfind('[')?;
    let index = integer_literal(left[open + 1..].strip_suffix(']')?)?;
    let base = left[..open].trim().to_string();
    if !(base.contains("->") || base.contains('.')) {
        return None;
    }
    Some((base, index))
}

fn order_variants(part: &View, source: &[char]) -> Vec<(Text, Text)> {
    let clean = &part.clean;
    let mut output = vec![];
    let Some(fend) = close(clean, part.opening, '{', '}') else { return vec![] };
    let mut blocks = vec![(part.opening, fend)];
    for (_, brace, end) in for_loops(part) {
        blocks.push((brace, end));
    }
    for (brace, end) in blocks {
        let Some(list) = statements(clean, brace + 1, end - 1) else { continue };
        for index in 0..list.len().saturating_sub(1) {
            let (s, e) = list[index];
            let Some((name, value)) = assignment(clean, s, e) else { continue };
            let Some(number) = integer_literal(&value) else { continue };
            let Some((left, right)) = assignment(clean, list[index + 1].0, list[index + 1].1) else { continue };
            let Some((base, slot)) = element(&left) else { continue };
            if right != name || left.contains(&name) {
                continue;
            }
            // the local is written again before any read, here and through the end of the function
            let rest: Vec<(usize, usize)> = list[index + 2..].to_vec();
            let mut dead = false;
            for &(a, b) in &rest {
                let st = text(&clean[a..b]);
                if !mentions(&st, &name) {
                    continue;
                }
                dead = assignment(clean, a, b).is_some_and(|(l, r)| l == name && !mentions(&r, &name));
                break;
            }
            let after = text(&clean[end..part.end]);
            if !dead && brace != part.opening && !rest.iter().any(|&(a, b)| mentions(&text(&clean[a..b]), &name)) {
                // a loop body: the value is dead around the back edge when the body writes it before any read
                let first = list.iter().find(|&&(a, b)| mentions(&text(&clean[a..b]), &name));
                dead = first.is_some_and(|&(a, b)| {
                    let st = text(&clean[a..b]);
                    assignment(clean, a, b).is_some_and(|(l, r)| l == name && !mentions(&r, &name))
                        || re(&format!(r"^do\s*\{{\s*{name}\s*=\s*[^;{{}}]*;\s*\}}\s*while\s*\(\s*0\s*\)\s*;$"))
                            .match_at(&cs(st.trim()), 0)
                            .is_some_and(|_| !mentions(st.split_once('=').unwrap().1, &name))
                });
            }
            if !dead || (brace != part.opening && mentions(&after, &name)) {
                continue;
            }
            // the run of sibling stores ending just before the pair
            let mut first = index;
            while first > 0 {
                let (a, b) = list[first - 1];
                match assignment(clean, a, b).and_then(|(l, _)| element(&l)) {
                    Some((other, _)) if other == base => first -= 1,
                    _ => break,
                }
            }
            if first == index {
                continue;
            }
            let indices: Vec<i64> = list[first..index]
                .iter()
                .map(|&(a, b)| element(&assignment(clean, a, b).unwrap().0).unwrap().1)
                .collect();
            let Some(position) = (0..indices.len()).find(|&p| indices[p] > slot) else { continue };
            let line = format!("{left} = {value};");
            let target = list[first + position].0;
            let mut edits = vec![(target, target, cs(&format!("{line}\n        ")))];
            edits.push((list[index - 1].1, list[index + 1].1, vec![]));
            let _ = number;
            output.push((cs(ORDER), edit(source, &edits)));
        }
    }
    output
}

fn guard_variants(part: &View, source: &[char]) -> Vec<(Text, Text)> {
    let clean = &part.clean;
    let locals = locals_for(part);
    let Some(fend) = close(clean, part.opening, '{', '}') else { return vec![] };
    let Some(list) = statements(clean, part.opening + 1, fend - 1) else { return vec![] };
    let mut output = vec![];
    for index in 1..list.len() {
        let (fs, fe) = list[index];
        if !text(&clean[fs..fe]).starts_with("for") {
            continue;
        }
        let Some((_, brace, end)) = for_loops(part).into_iter().find(|&(p, _, _)| p > fs && p < fe) else { continue };
        if end != fe {
            continue;
        }
        let paren = (fs..brace).find(|&p| clean[p] == '(').unwrap();
        let header = text(&source[paren + 1..close(clean, paren, '(', ')').unwrap() - 1]);
        let parts: Vec<&str> = header.split(';').map(str::trim).collect();
        if parts.len() != 3 {
            continue;
        }
        let Some(test) = re(r"^([A-Za-z_]\w*)\s*<\s*([A-Za-z_]\w*)$").match_at(&cs(parts[1]), 0) else { continue };
        let t1 = cs(parts[1]);
        let (iv, bound) = (text(&t1[test[2].unwrap()..test[3].unwrap()]), text(&t1[test[4].unwrap()..test[5].unwrap()]));
        if parts[2] != format!("{iv}++") && parts[2] != format!("++{iv}") {
            continue;
        }
        let inits: Vec<&str> = parts[0].split(',').map(str::trim).collect();
        let zero = inits.iter().any(|i| {
            let chain: Vec<&str> = i.split('=').map(str::trim).collect();
            chain.len() >= 2 && chain[..chain.len() - 1].contains(&iv.as_str()) && chain.last() == Some(&"0")
        });
        let body = &clean[brace + 1..end - 1];
        let changed = |w: &str| re(&format!(r"\b{w}\b\s*(?:=(?!=)|[-+*/%&|^]=|<<=|>>=|\+\+|--)|(?:\+\+|--)\s*{w}\b"));
        if !zero || jumps(body) || changed(&iv).search(body, 0).is_some() || changed(&bound).search(body, 0).is_some() {
            continue;
        }
        // the statement before: `b = f(..);`
        let (ps, pe) = list[index - 1];
        let Some((b, call)) = assignment(clean, ps, pe) else { continue };
        if re(r"^[A-Za-z_]\w*$").match_at(&cs(&b), 0).is_none()
            || re(r"^[A-Za-z_]\w*\s*\(").match_at(&cs(&call), 0).is_none()
        {
            continue;
        }
        let Some(bdecl) = locals.iter().find(|d| text(d.name(part)) == b) else { continue };
        let btype = text(bdecl.type_(part));
        let after = &list[index + 1..];
        for temp in &locals {
            let t = text(temp.name(part));
            if t == b || t == iv || t == bound || text(temp.type_(part)) != btype {
                continue;
            }
            let span = text(&clean[ps..fe]);
            if mentions(&span, &t) {
                continue;
            }
            // its next reference after the loop is a plain write
            let next = after.iter().find(|&&(a, z)| mentions(&text(&clean[a..z]), &t));
            let Some(&(a, z)) = next else { continue };
            if !assignment(clean, a, z).is_some_and(|(l, r)| l == t && !mentions(&r, &t)) {
                continue;
            }
            let call_src = text(&source[ps..pe]);
            let call_src = call_src.trim().strip_suffix(';').unwrap().splitn(2, '=').nth(1).unwrap().trim().to_string();
            let mut out = format!("{t} = {call_src};");
            let mut bound_in_init = false;
            for i in &inits {
                if mentions(i, &b) {
                    bound_in_init = true;
                }
                out.push_str(&format!("\n    {i};"));
            }
            if bound_in_init {
                continue;
            }
            out.push_str(&format!("\n    {b} = {t};\n    if ({bound} > 0) {{\n    do "));
            let block = text(&source[brace..end]);
            out.push_str(&block);
            out.push_str(&format!(" while (++{iv} < {bound});\n    }}"));
            output.push((cs(GUARD), edit(source, &[(ps, fe, cs(&out))])));
        }
    }
    output
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let mut output = fence_variants(&part, source);
    output.extend(order_variants(&part, source));
    output.extend(guard_variants(&part, source));
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_constant_pin.variants" if args.len() == 2 => {
            let children = variants(&text_arg(args[0]), &text_arg(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

fn text_arg(a: &str) -> Text {
    super::fmt::text(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(source: &str, family: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"))
            .into_iter()
            .filter(|(f, _)| text(f) == family)
            .map(|(_, c)| text(&c))
            .collect()
    }

    const LOOP: &str = "s32 f(Vtx *t, s32 n, s32 b) {\n    s32 i;\n    s32 k;\n    s32 value;\n    for (i = k = 0; i < n; i++) {\n        Vtx *v = &t[k++ + b];\n        Vtx *w;\n        v->ob[0] = i;\n        v->cn[0] = 0xFF;\n        v->cn[1] = 0;\n        w = &t[k++ + b];\n        value = 0xFF;\n        w->cn[0] = value;\n        value = 0;\n        w->cn[1] = value;\n    }\n    return k;\n}\n";

    #[test]
    fn fences_the_constant_at_the_loop_top() {
        let children = kids(LOOP, FENCE);
        assert_eq!(children.len(), 1, "{children:?}");
        let child = &children[0];
        assert!(child.contains("Vtx *v;\n        Vtx *w;\n        do { value = 0xFF; } while (0);\n        v = &t[k++ + b];\n        v->ob[0] = i;\n        v->cn[0] = value;"), "{child}");
        assert!(child.contains("        value = 0xFF;\n        w->cn[0] = value;"), "{child}");
    }

    #[test]
    fn fence_declines_a_read_before_the_set_or_a_jump() {
        assert!(kids(&LOOP.replace("v->ob[0] = i;", "v->ob[0] = value;"), FENCE).is_empty());
        assert!(kids(&LOOP.replace("v->ob[0] = i;", "if (i) continue;"), FENCE).is_empty());
        assert!(kids(&LOOP.replace("v->cn[0] = 0xFF;", "v->cn[0] = 0xFE;"), FENCE).is_empty());
    }

    const RUN: &str = "void f(Vtx *v, s32 x) {\n    s32 value;\n    v->cn[0] = 0xFF;\n    v->cn[2] = 0xFF;\n    value = 0;\n    v->cn[1] = value;\n    v->cn[3] = x;\n    value = 3;\n    g(value);\n}\n";

    #[test]
    fn puts_the_literal_store_back_in_index_order() {
        let children = kids(RUN, ORDER);
        assert_eq!(children.len(), 1, "{children:?}");
        assert!(children[0].contains("v->cn[0] = 0xFF;\n    v->cn[1] = 0;\n        v->cn[2] = 0xFF;\n    v->cn[3] = x;"), "{}", children[0]);
        assert!(!children[0].contains("value = 0;"));
    }

    #[test]
    fn orders_in_a_loop_whose_top_writes_the_local() {
        let source = "void f(Vtx *v, s32 n) {\n    s32 i;\n    s32 value;\n    for (i = 0; i < n; i++) {\n        do { value = 0xFF; } while (0);\n        v[i].cn[0] = value;\n        v->cn[0] = 0xFF;\n        v->cn[2] = 0xFF;\n        value = 0;\n        v->cn[1] = value;\n    }\n}\n";
        let children = kids(source, ORDER);
        assert_eq!(children.len(), 1, "{children:?}");
        assert!(children[0].contains("v->cn[1] = 0;"));
        assert!(kids(&source.replace("        do { value = 0xFF; } while (0);\n", ""), ORDER).is_empty());
    }

    #[test]
    fn order_declines_a_live_local() {
        assert!(kids(&RUN.replace("    value = 3;\n    g(value);", "    g(value);"), ORDER).is_empty());
        assert!(kids(&RUN.replace("v->cn[2] = 0xFF;", "w->cn[2] = 0xFF;"), ORDER).is_empty());
    }

    const GUARDED: &str = "s32 f(s32 n) {\n    s32 i;\n    s32 k;\n    s32 b;\n    s32 t;\n    b = slot(n - 1);\n    for (i = k = 0; i < n; i++) {\n        k += b;\n    }\n    t = k;\n    use(b, t);\n    return t;\n}\n";

    #[test]
    fn guards_a_do_while_after_the_call_copy() {
        let children = kids(GUARDED, GUARD);
        assert_eq!(children.len(), 1, "{children:?}");
        assert!(children[0].contains("t = slot(n - 1);\n    i = k = 0;\n    b = t;\n    if (n > 0) {\n    do {\n        k += b;\n    } while (++i < n);\n    }\n    t = k;"), "{}", children[0]);
    }

    #[test]
    fn guard_declines_unsafe_shapes() {
        assert!(kids(&GUARDED.replace("k += b;", "k += b; i++;"), GUARD).is_empty());
        assert!(kids(&GUARDED.replace("k += b;", "if (k) break;"), GUARD).is_empty());
        assert!(kids(&GUARDED.replace("i = k = 0;", "i = k = 1;"), GUARD).is_empty());
        assert!(kids(&GUARDED.replace("    t = k;\n", "    k = t;\n"), GUARD).is_empty());
    }
}
