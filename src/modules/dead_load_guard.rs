//! An empty guard on a global's bits (`if (G & 0x100) { }`), whose load the target keeps with nothing reading it,
//! written as a nested identical-arm guard over the next one to three statements `R`:
//! `if (G & 0x100) { if (G & 0x200) { R } else { R } } else { R }`.
//!
//! An empty `if` loses its load: flow.c deletes the dead `and` and the load before allocation. Identical arms keep the
//! branches until jump2 (after reload) cross-jumps them and deletes each branch with `delete_computation`, which walks
//! back from the compare deleting the setter of every register with a `REG_DEAD` note on it, and stops at a jump or a
//! label. With one level the outer compare is the load's last use and the walk deletes the load too; nested, the inner
//! compare is the last use and the outer branch stands between it and the load, so only the `and`s go and the load stays,
//! as in the target (jump.c, read in the GCC 2.7.2 and 2.8.1 sources; `dead_float_extend_keep` does the same for a
//! float conversion).
//!
//! An N64 camera routine (SN64 gcc 2.7.2 `-O2`, 774 instructions) kept `lui/lhu` of a flag halfword after a store and
//! before a block of loads; this took it from 200 to 0. `R` is copied three times, and each copy adds references to the
//! pseudos it uses before global.c ranks them, so five statements of camera updates made the camera pointer outrank a
//! local and swap two saved registers (1425); two statements did not. The guard's join also ends `R`'s block, so a member
//! `R` reads and the next statements update (`s0 = t->x - cam->x; ...; cam->x += (s0 >> 2) / 2;`) was loaded twice
//! (720); the children that carry it in a local of its own across the join (`tq = t->x; pm = cam->x; s0 = tq - pm;
//! ...; pm += (s0 >> 2) / 2; cam->x = pm;`, the operand read first so the loads keep their order) were 0. Both shapes
//! are offered for each `R`, carried first.
//!
//! The rewrite is exact C: `R` runs once on every path, after the same tests (which only read), and a carried member is
//! not written between its read and its update; the carried locals have the types of the local and the member (the
//! member's from the source's `typedef struct` layout).
use super::local_line_scan::{declaration, has_effect, indent, is_ident, member_of, mentions_any, simple_assign, Body};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "dead_load_guard";
const LIMIT: usize = 8;
const MOST: usize = 3;
/// How far after `R` the member's update may be.
const REACH: usize = 4;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 183,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

/// `X & K` with a constant `K`: `(X, K)`.
fn masked(c: &str) -> Option<(String, u64)> {
    let (x, k) = c.rsplit_once('&')?;
    let (x, k) = (x.trim(), k.trim());
    if x.ends_with('&') || x.is_empty() {
        return None;
    }
    let v = if let Some(h) = k.strip_prefix("0x").or_else(|| k.strip_prefix("0X")) {
        u64::from_str_radix(h, 16).ok()?
    } else {
        k.parse().ok()?
    };
    (v != 0 && v < 1 << 30).then(|| (x.to_string(), v))
}

/// The empty guard on line `i`: its condition, and the line after it.
fn empty_guard(lines: &[String], i: usize) -> Option<(String, usize)> {
    let t = lines[i].trim();
    let rest = t.strip_prefix("if")?.trim_start().strip_prefix('(')?;
    let (cond, after) = rest.rsplit_once(')')?;
    let after = after.trim();
    if after == "{ }" || after == "{}" {
        return Some((cond.trim().to_string(), i + 1));
    }
    (after == "{" && lines.get(i + 1)?.trim() == "}").then(|| (cond.trim().to_string(), i + 2))
}

/// A statement `R` may hold: one line, no braces, no jumps, not a declaration.
fn plain(line: &str) -> bool {
    let t = line.trim();
    t.ends_with(';')
        && !t.contains('{')
        && !t.contains('}')
        && declaration(line).is_none()
        && !["return", "break", "continue", "goto"].iter().any(|w| t.starts_with(w))
}

/// `a = q - p->m;`: `(a, q, p, m)`.
fn member_difference(line: &str) -> Option<(String, String, String, String)> {
    let (a, rhs) = simple_assign(line)?;
    let (q, pm) = rhs.rsplit_once(" - ")?;
    let (p, m) = pm.trim().split_once("->")?;
    let q = q.trim();
    (is_ident(p.trim()) && is_ident(m.trim()) && !q.is_empty() && !q.contains(" - ") && !q.contains(" + "))
        .then(|| (a, q.to_string(), p.trim().to_string(), m.trim().to_string()))
}

/// `p->m += e;` or `p->m -= e;`: `(op, e)`.
fn member_update(line: &str, p: &str, m: &str) -> Option<(char, String)> {
    let t = line.trim().strip_suffix(';')?;
    let rest = t.strip_prefix(&format!("{p}->{m}"))?.trim_start();
    for op in ['+', '-'] {
        if let Some(e) = rest.strip_prefix(&format!("{op}=")) {
            return Some((op, e.trim().to_string()));
        }
    }
    None
}

/// Whether `line` may write `member`: an assignment to it, a store through a pointer, or a call.
fn stores(line: &str, member: &str) -> bool {
    let t = line.trim_start();
    if t.starts_with('*') {
        return true;
    }
    let rhs = match t.find('=') {
        Some(p) => &t[p + 1..],
        None => t,
    };
    if has_effect(rhs.trim_start_matches('=')) {
        return true;
    }
    match t.strip_prefix(member) {
        Some(rest) => {
            let rest = rest.trim_start();
            rest.starts_with('=') && !rest.starts_with("==") || ["+=", "-=", "|=", "&=", "^=", "*=", "/=", "<<=", ">>=", "++", "--"].iter().any(|op| rest.starts_with(op))
        }
        None => false,
    }
}

fn block(r: &[String], ind: &str) -> String {
    r.iter().map(|l| format!("{ind}{}\n", l.trim())).collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let src: String = source.iter().collect();
    let fname: String = name.iter().collect();
    let Some(b) = Body::new(&src, &fname) else { return vec![] };
    // the layouts are read without comments (`/* 0x22 */` beside a member)
    let clean = super::csource::blank(source);
    let Some(decl_end) = (b.first..b.last).take_while(|&l| b.decl_lines[l] || b.lines[l].trim().is_empty()).filter(|&l| b.decl_lines[l]).last()
    else {
        return vec![];
    };
    let unit = "    ";
    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen: Vec<String> = vec![];
    for i in decl_end + 1..b.last {
        let Some((cond, next)) = empty_guard(&b.lines, i) else { continue };
        let Some((x, k)) = masked(&cond) else { continue };
        let inner = format!("{x} & 0x{:X}", if k << 1 < 1 << 30 { k << 1 } else { k >> 1 });
        let ind = indent(&b.lines[i]);
        let stmts: Vec<usize> = (next..b.last).take_while(|&l| plain(&b.lines[l]) && b.depth[l] == b.depth[i]).take(MOST).collect();
        let mut children = vec![];
        for n in 1..=stmts.len() {
            let r: Vec<String> = stmts[..n].iter().map(|&l| b.lines[l].clone()).collect();
            // the carried shape: a member read in `R` that a statement soon after updates
            for (s, line) in r.iter().enumerate() {
                let Some((a, q, p, m)) = member_difference(line) else { continue };
                let Some(aty) = b.type_of(&a) else { continue };
                let Some(pty) = b.type_of(&p) else { continue };
                let Some(record) = pty.strip_suffix('*').map(str::trim) else { continue };
                let Some((_, mty)) = member_of(&clean, record, &m) else { continue };
                let after = stmts[n - 1] + 1;
                let Some(u) = (after..(after + REACH).min(b.last)).find(|&l| member_update(&b.lines[l], &p, &m).is_some()) else { continue };
                let member = format!("{p}->{m}");
                // nothing between the read and the update may write the member or the pointer
                if (stmts[s] + 1..u).any(|l| stores(&b.lines[l], &member)) {
                    continue;
                }
                if (stmts[s] + 1..u).any(|l| simple_assign(&b.lines[l]).is_some_and(|(lhs, _)| lhs == p)) || mentions_any(&q, &a) {
                    continue;
                }
                let (op, e) = member_update(&b.lines[u], &p, &m).unwrap();
                let tq = b.fresh("tq");
                let pm = b.fresh("pm");
                let mut carried = r.clone();
                carried[s] = format!("{tq} = {q};\n{pm} = {member};\n{a} = {tq} - {pm};");
                let carried: Vec<String> = carried.iter().flat_map(|l| l.split('\n').map(str::to_string).collect::<Vec<_>>()).collect();
                let mut lines = b.lines.clone();
                lines[u] = format!("{}{pm} {op}= {e};\n{}{member} = {pm};", indent(&b.lines[u]), indent(&b.lines[u]));
                let decls = format!("{}{aty} {tq};\n{}{mty} {pm};", indent(&b.lines[decl_end]), indent(&b.lines[decl_end]));
                children.push((lines, carried, n, Some(decls)));
            }
            children.push((b.lines.clone(), r, n, None));
        }
        for (mut lines, r, n, decls) in children {
            let inner_ind = format!("{ind}{unit}{unit}");
            let guard = format!(
                "{ind}if ({cond}) {{\n{ind}{unit}if ({inner}) {{\n{}{ind}{unit}}} else {{\n{}{ind}{unit}}}\n{ind}}} else {{\n{}{ind}}}",
                block(&r, &inner_ind),
                block(&r, &inner_ind),
                block(&r, &format!("{ind}{unit}")),
            );
            lines[i] = guard;
            for l in i + 1..stmts[n - 1] + 1 {
                lines[l] = super::local_line_scan::GONE.to_string();
            }
            if let Some(d) = decls {
                lines[decl_end] = format!("{}\n{d}", lines[decl_end]);
            }
            let child = super::local_line_scan::finish(&lines);
            if child != src && !seen.contains(&child) && out.len() < LIMIT {
                seen.push(child.clone());
                out.push((cs(FAMILY), cs(&child)));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dead_load_guard.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, c)| c.into_iter().collect()).collect()
    }

    const CAM: &str = concat!(
        "typedef struct { s32 x, y, z; s32 tx, ty, tz; } C;\n",
        "extern u16 F;\n",
        "void f(C *cam) {\n",
        "    s32 s0;\n",
        "    s32 s1;\n",
        "\n",
        "    if (F & 0x100) {\n",
        "    }\n",
        "    s0 = cam->tx - cam->x;\n",
        "    s1 = cam->tz - cam->z;\n",
        "    cam->x += (s0 >> 2) / 2;\n",
        "    cam->z += (s1 >> 2) / 2;\n",
        "}\n",
    );

    #[test]
    fn nests_identical_arms_and_carries_the_member_across_the_join() {
        let out = run(CAM);
        let want = concat!(
            "    s32 s1;\n",
            "    s32 tq;\n",
            "    s32 pm;\n",
            "\n",
            "    if (F & 0x100) {\n",
            "        if (F & 0x200) {\n",
            "            tq = cam->tx;\n",
            "            pm = cam->x;\n",
            "            s0 = tq - pm;\n",
            "            s1 = cam->tz - cam->z;\n",
            "        } else {\n",
            "            tq = cam->tx;\n",
            "            pm = cam->x;\n",
            "            s0 = tq - pm;\n",
            "            s1 = cam->tz - cam->z;\n",
            "        }\n",
            "    } else {\n",
            "        tq = cam->tx;\n",
            "        pm = cam->x;\n",
            "        s0 = tq - pm;\n",
            "        s1 = cam->tz - cam->z;\n",
            "    }\n",
            "    pm += (s0 >> 2) / 2;\n",
            "    cam->x = pm;\n",
            "    cam->z += (s1 >> 2) / 2;\n",
        );
        assert!(out.iter().any(|c| c.contains(want)), "{}", out.join("\n-----\n"));
        // the plain shape over one statement
        assert!(out.iter().any(|c| c.contains("        if (F & 0x200) {\n            s0 = cam->tx - cam->x;\n        } else {\n")));
    }

    #[test]
    fn needs_an_empty_guard_on_masked_bits() {
        assert!(run(&CAM.replace("    if (F & 0x100) {\n    }\n", "    if (F) {\n    }\n")).is_empty());
        assert!(run(&CAM.replace("    if (F & 0x100) {\n    }\n", "    if (F & 0x100) {\n        s1 = 0;\n    }\n")).is_empty());
    }
}
