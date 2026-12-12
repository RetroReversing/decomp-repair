//! Give a `copy - -product` sum one more reference before combine, and fuse staged axis sums into their stores.
//!
//! GCC 2.7's local-alloc ranks a block's quantities by `floor_log2(refs) * refs / life`, with `refs` counted by flow
//! before combine. Writing `x = a - -b` as `{ s32 t = b + b; x = a - (b - t); }` reads `b` once more there, and
//! combine folds it back to the same `a + b`, so only the count changes: 6 becomes 7, which lifts the product's
//! quantity above a neighbour of nearly the same rank (12/22 against 10/18) without lifting it past the one above.
//!
//! A 486-instruction SN64 GCC 2.7.2 object update needed that together with fusing its staged sums into the stores
//! (`sx = vx - -sx; ... obj->sx = sx;` -> `obj->sx = vx - -sx;`, the fused sum being set once, so the scheduler pairs
//! each with its store) and writing the copies in the stores' order: 25 -> 0. The fused form alone scored 60 and the
//! extra reference alone 25, so `fused_axis_sum_extra_reference` emits them together, one child per axis given the
//! extra reference, plus the fused form without it. `sum_extra_reference` offers the extra reference on any single
//! `x = a - -b;` whose `b` is a plain local.
use super::integer_repair_support::{edit, view, IDENT, INTEGER};
use super::pattern_repairs::{finditer, group, re, span, Edit};
use super::{cs, escape, RustRepairMeta};

const SINGLE: &str = "sum_extra_reference";
const FUSED: &str = "fused_axis_sum_extra_reference";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: SINGLE,
    families: &[SINGLE, FUSED],
    needs: &["source", "name"],
    order: 117,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Child = (Vec<char>, Vec<char>);

fn string(chars: &[char]) -> String {
    chars.iter().collect()
}

fn esc(name: &str) -> String {
    string(&escape(&cs(name)))
}

fn word(name: &str) -> crate::pyre::Regex {
    re(&format!(r"\b{}\b", esc(name)))
}

fn starts_statement(clean: &[char], position: usize) -> bool {
    let mut p = position;
    while p > 0 && (clean[p - 1] == ' ' || clean[p - 1] == '\t') {
        p -= 1;
    }
    p == 0 || matches!(clean[p - 1], ';' | '{' | '}' | '\n')
}

/// The span to delete for a statement: the line too when nothing else is on it.
fn statement_cut(source: &[char], start: usize, end: usize) -> (usize, usize) {
    let mut a = start;
    while a > 0 && (source[a - 1] == ' ' || source[a - 1] == '\t') {
        a -= 1;
    }
    let mut b = end;
    while b < source.len() && (source[b] == ' ' || source[b] == '\t') {
        b += 1;
    }
    if (a == 0 || source[a - 1] == '\n') && (b == source.len() || source[b] == '\n') {
        (a, (b + 1).min(source.len()))
    } else {
        (start, b)
    }
}

fn indent_of(source: &[char], position: usize) -> String {
    let mut a = position;
    while a > 0 && source[a - 1] != '\n' {
        a -= 1;
    }
    source[a..].iter().take_while(|c| **c == ' ' || **c == '\t').collect()
}

/// A name for the doubled temporary that the function does not use.
fn fresh(clean: &[char]) -> String {
    let mut name = String::from("twice");
    let mut n = 1;
    while word(&name).search(clean, 0).is_some() {
        n += 1;
        name = format!("twice{n}");
    }
    name
}

fn extra_reference(target: &str, copy: &str, product: &str, temp: &str) -> String {
    format!("{{ s32 {temp} = {product} + {product}; {target} = {copy} - ({product} - {temp}); }}")
}

fn single(source: &[char], name: &[char]) -> Vec<Child> {
    let Some(part) = view(source, name) else {
        return Vec::new();
    };
    let clean = &part.clean;
    // A local integer of the function (`s32 a, b;` declarations count too).
    let local = |name: &str| {
        re(&format!(r"\b{INTEGER}\s+(?:{IDENT}\s*(?:=[^,;]*)?,\s*)*{}\s*[,;=]", esc(name)))
            .search(part.body(), 0)
            .is_some()
    };
    let temp = fresh(clean);
    let sum = re(&format!(r"([^;{{}}\n=]*[^;{{}}\n=!<>+\-*/%&|^ \t])\s*=\s*({IDENT})\s*-\s*-\s*({IDENT})\s*;"));
    let mut children = Vec::new();
    for m in finditer(&sum, clean, part.opening + 1, part.end) {
        let (start, end) = span(&m, 0);
        let target = string(group(clean, &m, 1)).trim().to_string();
        let copy = string(group(clean, &m, 2));
        let product = string(group(clean, &m, 3));
        if !starts_statement(clean, start) || !local(&product) || target.is_empty() {
            continue;
        }
        let lead = start + clean[start..end].iter().take_while(|c| c.is_whitespace()).count();
        let text = extra_reference(&target, &copy, &product, &temp);
        children.push((cs(SINGLE), edit(source, &[(lead, end, cs(&text))])));
        if children.len() >= 8 {
            break;
        }
    }
    children
}

struct Axis {
    copy: (usize, usize),
    copy_target: String,
    copy_source: String,
    sum: (usize, usize),
    store: (usize, usize),
    store_target: String,
    product: String,
}

fn fused(source: &[char], name: &[char]) -> Vec<Child> {
    let Some(part) = view(source, name) else {
        return Vec::new();
    };
    let clean = &part.clean;
    let sum = re(&format!(r"\b({IDENT})\s*=\s*({IDENT})\s*-\s*-\s*\1\s*;"));
    let copy = re(&format!(r"\b({IDENT})\s*=\s*({IDENT})\s*;"));
    let store = re(&format!(r"({IDENT}\s*(?:->|\.)\s*{IDENT})\s*=\s*({IDENT})\s*;"));
    let sums: Vec<_> = finditer(&sum, clean, part.opening + 1, part.end)
        .into_iter()
        .filter(|m| starts_statement(clean, span(m, 0).0))
        .collect();
    let mut axes: Vec<Axis> = Vec::new();
    for s in &sums {
        let product = string(group(clean, s, 1));
        let copy_target = string(group(clean, s, 2));
        let (sum_start, sum_end) = span(s, 0);
        // The copy feeding this sum: the last `copy_target = name;` before it.
        let Some(c) = finditer(&copy, clean, part.opening + 1, sum_start)
            .into_iter()
            .filter(|c| starts_statement(clean, span(c, 0).0) && string(group(clean, c, 1)) == copy_target)
            .last()
        else {
            continue;
        };
        // The store of the sum: the first `lvalue = product;` after it, with nothing between touching either name.
        let Some(st) = finditer(&store, clean, sum_end, part.end)
            .into_iter()
            .find(|st| string(group(clean, st, 2)) == product)
        else {
            continue;
        };
        let (store_start, store_end) = span(&st, 0);
        let between = &clean[sum_end..store_start];
        if word(&product).search(between, 0).is_some() || word(&copy_target).search(between, 0).is_some() {
            continue;
        }
        // The product is dead after its store until it is written again.
        let after = &clean[store_end..part.end];
        if let Some(next) = word(&product).search(after, 0) {
            let rest: String = after[next[1].unwrap()..].iter().take(3).collect();
            let rest = rest.trim_start();
            if !(rest.starts_with('=') && !rest.starts_with("==")) {
                continue;
            }
        }
        axes.push(Axis {
            copy: span(&c, 0),
            copy_target,
            copy_source: string(group(clean, &c, 2)),
            sum: (sum_start, sum_end),
            store: (store_start, store_end),
            store_target: string(group(clean, &st, 1)),
            product,
        });
    }
    if axes.len() < 2 || axes.len() > 4 {
        return Vec::new();
    }
    // Every copy comes before every sum, and the stores follow all the sums: the staged shape.
    let first_sum = axes.iter().map(|a| a.sum.0).min().unwrap();
    let last_sum = axes.iter().map(|a| a.sum.1).max().unwrap();
    if axes.iter().any(|a| a.copy.1 > first_sum || a.store.0 < last_sum) {
        return Vec::new();
    }
    let mut by_store: Vec<usize> = (0..axes.len()).collect();
    by_store.sort_by_key(|&i| axes[i].store.0);
    let first = axes.iter().min_by_key(|a| a.sum.0).unwrap();
    let indent = indent_of(source, first.sum.0);
    // The copies go where the first sum was, in the stores' order.
    let anchor = statement_cut(source, first.sum.0, first.sum.1).0;
    let temp = fresh(clean);
    let mut base: Vec<Edit> = Vec::new();
    for a in &axes {
        let cut = statement_cut(source, a.copy.0, a.copy.1);
        base.push((cut.0, cut.1, Vec::new()));
        let cut = statement_cut(source, a.sum.0, a.sum.1);
        base.push((cut.0, cut.1, Vec::new()));
    }
    let copies: String = by_store
        .iter()
        .map(|&i| format!("{indent}{} = {};\n", axes[i].copy_target, axes[i].copy_source))
        .collect();
    let mut children = Vec::new();
    for extra in std::iter::once(None).chain((0..axes.len()).map(Some)) {
        let mut edits = base.clone();
        edits.push((anchor, anchor, cs(&copies)));
        for (i, a) in axes.iter().enumerate() {
            let text = if extra == Some(i) {
                extra_reference(&a.store_target, &a.copy_target, &a.product, &temp)
            } else {
                format!("{} = {} - -{};", a.store_target, a.copy_target, a.product)
            };
            edits.push((a.store.0, a.store.1, cs(&text)));
        }
        children.push((cs(FUSED), edit(source, &edits)));
    }
    children
}

pub fn variants(source: &[char], name: &[char]) -> Vec<Child> {
    let mut children = fused(source, name);
    children.extend(single(source, name));
    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "sum_extra_reference.variants" {
        return None;
    }
    Some(list(&variants(&text(args[0]), &text(args[1])), |(family, source)| {
        tuple(&[s(family), s(source)])
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAGED: &str = "void f(Obj *obj, s32 vz) {
    s32 vx, vy;
    s16 x, y, z;
    {
        s32 sx, sy, sz;
        x = table[0].x;
        y = table[0].y;
        z = table[0].z;
        sx = (x >> 5) * vz;
        sy = (y >> 5) * vz;
        sz = (z >> 5) * vz;
        vx = x; vz = z; vy = y;
        sx = vx - -sx;
        sy = vy - -sy;
        sz = vz - -sz;
        obj->sx = sx;
        obj->sy = sy;
        obj->sz = sz;
    }
    vz = 0;
}";

    fn texts(source: &str) -> Vec<(String, String)> {
        variants(&cs(source), &cs("f")).into_iter().map(|(f, s)| (string(&f), string(&s))).collect()
    }

    #[test]
    fn fuses_the_sums_orders_the_copies_and_adds_one_reference_per_child() {
        let out = texts(STAGED);
        let fused: Vec<_> = out.iter().filter(|(f, _)| f == FUSED).collect();
        assert_eq!(fused.len(), 4);
        let plain = &fused[0].1;
        assert!(plain.contains("vx = x;\n        vy = y;\n        vz = z;\n        obj->sx = vx - -sx;"), "{plain}");
        assert!(plain.contains("obj->sz = vz - -sz;"));
        assert!(!plain.contains("sz = vz - -sz;\n        sz"));
        assert!(!plain.contains("vx = x; vz = z;"));
        let z = &fused[3].1;
        assert!(z.contains("{ s32 twice = sz + sz; obj->sz = vz - (sz - twice); }"), "{z}");
        assert!(z.contains("obj->sx = vx - -sx;"));
    }

    #[test]
    fn offers_the_extra_reference_on_a_single_sum() {
        let out = texts(STAGED);
        let single: Vec<_> = out.iter().filter(|(f, _)| f == SINGLE).collect();
        assert_eq!(single.len(), 3);
        assert!(single[2].1.contains("{ s32 twice = sz + sz; sz = vz - (sz - twice); }"));
        let fused_source = "void f(Obj *obj, s32 a) {\n    s32 b = g();\n    obj->x = a - -b;\n}";
        let one = texts(fused_source);
        assert_eq!(one.len(), 1);
        assert!(one[0].1.contains("{ s32 twice = b + b; obj->x = a - (b - twice); }"));
    }

    #[test]
    fn leaves_sums_whose_product_lives_on() {
        let used = STAGED.replace("    vz = 0;\n", "    vz = sz;\n");
        let fused: Vec<_> = texts(&used).into_iter().filter(|(f, _)| f == FUSED).collect();
        assert_eq!(fused.len(), 3);
        assert!(fused.iter().all(|(_, s)| s.contains("obj->sz = sz;")));
        let taken = STAGED.replace("s32 vx, vy;", "s32 vx, vy, twice;");
        assert!(texts(&taken).iter().any(|(_, s)| s.contains("s32 twice2 = sz + sz")));
    }
}
