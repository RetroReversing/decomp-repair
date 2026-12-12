//! Regroup a run of scaled axis sums `P = (A >> k) * S; ... V = A; ... P = V + P; obj->f = P;` the way one compiler
//! allocated them: the copies sink below the last product, each sum adds its copy first through `V - -P`, a copy
//! local that exists only to carry one axis is folded back into the scale variable `S` (dead after the products),
//! and a product that reused the table index local gets its own local.
//!
//! A 486-instruction SN64 GCC 2.7.2 object update (x/y/z read from a table row, each scaled by one shared factor and
//! added back to itself) went from 40 to 25 only with all four steps together: each alone, or any three, scored
//! 30 to 70, so the beam never reached it one step at a time. The steps change which pseudo registers local-alloc
//! sees tied and how long they live, so the three sums' registers follow the original order only as one change.
//! The children differ only in the order the sunk copies are written in.
use super::integer_repair_support::{edit, locals_for, member_or_goto_before, refs, view, IDENT, INTEGER, NUMBER};
use super::pattern_repairs::{close, finditer, group, re, span, Edit};
use super::{cs, escape, RustRepairMeta};

const FAMILY: &str = "scaled_axis_copy_regroup";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 116,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Child = (Vec<char>, Vec<char>);

fn string(chars: &[char]) -> String {
    chars.iter().collect()
}

fn word(name: &str) -> crate::pyre::Regex {
    re(&format!(r"\b{}\b", string(&escape(&cs(name)))))
}

/// A statement `T = R;` that starts a statement (after `;`, `{`, `}` or the line start).
fn starts_statement(clean: &[char], position: usize) -> bool {
    let mut p = position;
    while p > 0 && (clean[p - 1] == ' ' || clean[p - 1] == '\t') {
        p -= 1;
    }
    p == 0 || matches!(clean[p - 1], ';' | '{' | '}' | '\n')
}

/// The innermost `{ ... }` of the function holding `position`: (offset of `{`, offset of `}`).
fn enclosing_block(clean: &[char], opening: usize, position: usize) -> Option<(usize, usize)> {
    let mut depth = 0i32;
    let mut p = position;
    while p > opening {
        p -= 1;
        match clean[p] {
            '}' => depth += 1,
            '{' if depth == 0 => {
                let end = close(clean, p, '{', '}')?;
                return Some((p, end - 1));
            }
            '{' => depth -= 1,
            _ => {}
        }
    }
    None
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

fn permutations(items: &[usize]) -> Vec<Vec<usize>> {
    if items.len() <= 1 {
        return vec![items.to_vec()];
    }
    let mut out = Vec::new();
    for (i, first) in items.iter().enumerate() {
        let mut rest = items.to_vec();
        rest.remove(i);
        for mut tail in permutations(&rest) {
            tail.insert(0, *first);
            out.push(tail);
        }
    }
    out
}

struct Axis {
    product: (usize, usize),
    target: String,
    source: String,
    copy: (usize, usize),
    copy_target: String,
    sum: (usize, usize),
}

pub fn variants(source: &[char], name: &[char]) -> Vec<Child> {
    let Some(part) = view(source, name) else {
        return Vec::new();
    };
    let clean = &part.clean;
    let product = re(&format!(r"\b({IDENT})\s*=\s*\(\s*({IDENT})\s*>>\s*{NUMBER}\s*\)\s*\*\s*({IDENT})\s*;"));
    let products: Vec<_> = finditer(&product, clean, part.opening + 1, part.end)
        .into_iter()
        .filter(|m| starts_statement(clean, span(m, 0).0))
        .collect();
    let mut children = Vec::new();
    let mut scales: Vec<String> = products.iter().map(|m| string(group(clean, m, 3))).collect();
    scales.dedup();
    for scale in scales {
        let run: Vec<_> = products.iter().filter(|m| string(group(clean, m, 3)) == scale).collect();
        if run.len() < 2 {
            continue;
        }
        let Some((block_open, block_close)) = enclosing_block(clean, part.opening, span(run[0], 0).0) else {
            continue;
        };
        if run.iter().any(|m| enclosing_block(clean, part.opening, span(m, 0).0) != Some((block_open, block_close))) {
            continue;
        }
        let last_product = span(run[run.len() - 1], 0).1;
        let copy = re(&format!(r"\b({IDENT})\s*=\s*({IDENT})\s*;"));
        let copies: Vec<_> = finditer(&copy, clean, block_open + 1, block_close)
            .into_iter()
            .filter(|m| starts_statement(clean, span(m, 0).0))
            .collect();
        let mut axes = Vec::new();
        for m in &run {
            let target = string(group(clean, m, 1));
            let axis_source = string(group(clean, m, 2));
            if target == axis_source || target == scale {
                continue;
            }
            let Some(c) = copies.iter().find(|c| {
                string(group(clean, c, 2)) == axis_source && string(group(clean, c, 1)) != target
            }) else {
                continue;
            };
            let copy_target = string(group(clean, c, 1));
            let sum = re(&format!(
                r"\b{t}\s*=\s*(?:{c}\s*(?:\+|-\s*-)\s*{t}|{t}\s*\+\s*{c})\s*;",
                t = string(&escape(&cs(&target))),
                c = string(&escape(&cs(&copy_target)))
            ));
            let Some(s) = finditer(&sum, clean, last_product, block_close).into_iter().next() else {
                continue;
            };
            axes.push(Axis {
                product: span(m, 0),
                target,
                source: axis_source,
                copy: span(c, 0),
                copy_target,
                sum: span(&s, 0),
            });
        }
        if axes.len() < 2 || axes.len() > 4 {
            continue;
        }
        let first_sum = axes.iter().map(|a| a.sum.0).min().unwrap();
        // Sinking a copy is safe only when nothing between it and the products' end writes its source or reads it.
        let safe = axes.iter().all(|a| {
            let (from, to) = if a.copy.1 <= last_product { (a.copy.1, last_product) } else { (last_product, a.copy.0) };
            a.copy.0 < first_sum
                && word(&a.copy_target).search(&clean[from..to], 0).is_none()
                && re(&format!(r"\b{}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)", string(&escape(&cs(&a.source)))))
                    .search(&clean[from..to], 0)
                    .is_none()
        });
        if !safe {
            continue;
        }
        // Fold back the one copy local that carries only its axis, when the scale is dead after the products.
        let locals = locals_for(&part);
        let folds: Vec<usize> = (0..axes.len())
            .filter(|&i| {
                let a = &axes[i];
                a.copy_target != scale
                    && locals.iter().any(|d| {
                        string(d.name(&part)) == a.copy_target
                            && d.start < block_open
                            && refs(&part, d).len() == 2
                    })
            })
            .collect();
        let scale_free_after = {
            let tail = &clean[last_product..part.end];
            let reads: Vec<_> = word(&scale)
                .find_all(tail)
                .into_iter()
                .filter(|m| !member_or_goto_before(tail, m[0].unwrap()))
                .collect();
            match reads.first() {
                None => true,
                Some(m) => {
                    let after = &tail[m[1].unwrap()..];
                    let rest: String = after.iter().take(3).collect::<String>();
                    let rest = rest.trim_start();
                    rest.starts_with('=') && !rest.starts_with("==")
                }
            }
        };
        let fold = if folds.len() == 1 && scale_free_after { Some(folds[0]) } else { None };
        let mut edits: Vec<Edit> = Vec::new();
        // Split a product target that also served as the table index.
        for a in &axes {
            let decl = re(&format!(r"\b({INTEGER})\s+{}\s*=", string(&escape(&cs(&a.target)))));
            let Some(d) = finditer(&decl, clean, block_open + 1, a.product.0).into_iter().next() else {
                continue;
            };
            let before = &clean[span(&d, 0).1..a.product.0];
            if word(&a.target).search(before, 0).is_none() {
                continue;
            }
            let fresh = format!("{}Scaled", a.target);
            if word(&fresh).search(clean, 0).is_some() {
                continue;
            }
            let Some(semi) = clean[span(&d, 0).1..block_close].iter().position(|c| *c == ';') else {
                continue;
            };
            let decl_end = span(&d, 0).1 + semi + 1;
            let typ = string(group(clean, &d, 1));
            let indent = indent_of(source, span(&d, 0).0);
            edits.push((decl_end, decl_end, cs(&format!("\n{indent}{typ} {fresh};"))));
            for m in word(&a.target).find_all(&clean[a.product.0..block_close]) {
                let s = a.product.0 + m[0].unwrap();
                let e = a.product.0 + m[1].unwrap();
                if (a.copy.0..a.copy.1).contains(&s) {
                    continue;
                }
                if (a.sum.0..a.sum.1).contains(&s) || (a.product.0..a.product.1).contains(&s) {
                    continue;
                }
                edits.push((s, e, cs(&fresh)));
            }
        }
        let split: Vec<String> = axes
            .iter()
            .filter(|a| edits.iter().any(|(_, _, t)| string(t).contains(&format!(" {}Scaled;", a.target))))
            .map(|a| a.target.clone())
            .collect();
        let renamed = |a: &Axis| -> String {
            if split.contains(&a.target) {
                format!("{}Scaled", a.target)
            } else {
                a.target.clone()
            }
        };
        let carrier = |i: usize| -> String {
            if fold == Some(i) {
                scale.clone()
            } else {
                axes[i].copy_target.clone()
            }
        };
        for (i, a) in axes.iter().enumerate() {
            let t = renamed(a);
            let lead = clean[a.product.0..a.product.1].iter().position(|c| *c == '=').unwrap();
            edits.push((a.product.0, a.product.0 + lead, cs(&format!("{t} "))));
            edits.push((a.sum.0, a.sum.1, cs(&format!("{t} = {} - -{t};", carrier(i)))));
            let cut = statement_cut(source, a.copy.0, a.copy.1);
            edits.push((cut.0, cut.1, Vec::new()));
        }
        if let Some(i) = fold {
            let target = &axes[i].copy_target;
            if let Some(d) = locals.iter().find(|d| string(d.name(&part)) == *target) {
                let cut = statement_cut(source, d.start, d.end);
                edits.push((cut.0, cut.1, Vec::new()));
            }
        }
        let indent = indent_of(source, axes[0].product.0);
        let order: Vec<usize> = (0..axes.len()).collect();
        for permutation in permutations(&order).into_iter().take(6) {
            let lines: String = permutation
                .iter()
                .map(|&i| format!("\n{indent}{} = {};", carrier(i), axes[i].source))
                .collect();
            let mut all = edits.clone();
            all.push((last_product, last_product, cs(&lines)));
            let child = edit(source, &all);
            if child != source {
                children.push((cs(FAMILY), child));
            }
        }
    }
    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "scaled_axis_copy_regroup.variants" {
        return None;
    }
    Some(list(&variants(&text(args[0]), &text(args[1])), |(family, source)| {
        tuple(&[s(family), s(source)])
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const INPUT: &str = "typedef struct { short x, y, z; } Row;
extern Row table[];
void f(Obj *obj, Info *info, int t) {
    s32 vx, vy;
    s32 x, y, z;
    s32 vz;
    s32 vzCopy;
    vz = t;
    {
        s32 sx, sy;
        s32 row = info->type;
        x = table[row].x;
        y = table[row].y;
        vy = y;
        vx = x;
        sx = (x >> 5) * vz;
        sy = (y >> 5) * vz;
        z = table[row].z;
        row = (z >> 5) * vz;
        vzCopy = z;
        sx = vx - -sx;
        sy = vy - -sy;
        row = vzCopy + row;
        obj->sx = sx;
        obj->sy = sy;
        obj->sz = row;
    }
    vz = 0;
    obj->vz = vz + vx + vy;
}";

    fn children() -> Vec<String> {
        variants(&cs(INPUT), &cs("f")).into_iter().map(|(_, s)| string(&s)).collect()
    }

    #[test]
    fn regroups_every_axis_in_one_child() {
        let out = children();
        assert_eq!(out.len(), 6);
        let child = &out[0];
        assert!(child.contains("s32 row = info->type;\n        s32 rowScaled;"));
        assert!(child.contains("rowScaled = (z >> 5) * vz;"));
        assert!(child.contains("rowScaled = vz - -rowScaled;"));
        assert!(child.contains("obj->sz = rowScaled;"));
        assert!(child.contains("x = table[row].x;"));
        assert!(child.contains("z = table[row].z;"));
        assert!(!child.contains("vzCopy"));
        assert!(child.contains("sy = (y >> 5) * vz;"));
        let copies = child.find("rowScaled = (z >> 5) * vz;\n        vx = x;\n        vy = y;\n        vz = z;");
        assert!(copies.is_some(), "{child}");
        assert!(out.iter().any(|c| c.contains("* vz;\n        vx = x;\n        vz = z;\n        vy = y;")));
    }

    #[test]
    fn keeps_the_copy_local_when_the_scale_is_read_later() {
        let read_later = INPUT.replace("    vz = 0;\n    obj->vz = vz", "    obj->vz = vz");
        let out = variants(&cs(&read_later), &cs("f"));
        assert!(!out.is_empty());
        let child = string(&out[0].1);
        assert!(child.contains("row = vzCopy") || child.contains("rowScaled = vzCopy - -rowScaled;"));
        assert!(child.contains("s32 vzCopy;"));
    }

    #[test]
    fn leaves_copies_that_cannot_sink() {
        let written = INPUT.replace("        sx = (x >> 5) * vz;\n", "        sx = (x >> 5) * vz;\n        x = 0;\n");
        assert!(variants(&cs(&written), &cs("f")).is_empty());
        let one_axis = INPUT.replace("sy = (y >> 5) * vz;", "sy = y * vz;").replace("sx = (x >> 5) * vz;", "sx = x * vz;");
        assert!(variants(&cs(&one_axis), &cs("f")).is_empty());
    }
}
