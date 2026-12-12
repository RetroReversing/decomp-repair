//! A member's read-modify-write (`cam->flags |= 0x1000;`) written in steps on a local of the member's type: the load
//! hoisted above the one to three plain statements before it, the operation where the statement was, and the store
//! through a raw offset (`*(u16 *) ((u8 *) cam + 0x22) = f;`) or through the member again.
//!
//! GCC 2.7's alias rules (`MEM_IN_STRUCT_P`) let sched.c move a scalar global's load above a store to a structure member,
//! but not above a store through a plain pointer. An N64 camera routine (SN64 gcc 2.7.2 `-O2`, 774 instructions) had
//! `desiredDistance = 0x258; range = 0x27100; s3 = 0; s0 = 0x3000; cam->flags |= 0x1000; diff = (G - cam->angle) & 0xFFF;`
//! and the target loads `cam->flags` before the two constants and `G` after the store. Written as
//! `f = cam->flags; s3 = 0; s0 = 0x3000; f |= 0x1000; *(u16 *) ((u8 *) cam + 0x22) = f;` it went from 970 to 240: the
//! steps alone were 835, the raw store alone 360, so each hoist is offered with each store.
//!
//! The rewrite is exact C: the offset and type come from the source's own `typedef struct` layout (o32 sizes and
//! alignment), the load only moves above assignments to other locals that call nothing, and the new local has the
//! member's type, so the operation truncates as the member store did.
use super::local_line_scan::{finish, indent, is_ident, member_of, mentions_any, simple_assign, Body, GONE};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "member_rmw_steps";
const LIMIT: usize = 16;
const HOIST: usize = 3;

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

/// `p->m op= e;` or `p->m = p->m op e;`: `(p, m, op, e)`.
fn rmw(line: &str) -> Option<(String, String, String, String)> {
    let t = line.trim().strip_suffix(';')?;
    let arrow = t.find("->")?;
    let p = t[..arrow].trim();
    let rest = &t[arrow + 2..];
    let m_end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))?;
    let m = &rest[..m_end];
    let after = rest[m_end..].trim_start();
    if !is_ident(p) || !is_ident(m) {
        return None;
    }
    for op in ["|", "&", "^", "+", "-"] {
        if let Some(e) = after.strip_prefix(&format!("{op}=")) {
            let e = e.trim();
            if e.contains('=') || e.contains("->") || e.contains('(') || e.is_empty() {
                return None;
            }
            return Some((p.into(), m.into(), op.into(), e.into()));
        }
    }
    let e = after.strip_prefix('=')?.trim();
    let same = format!("{p}->{m}");
    let e = e.strip_prefix(&same)?.trim_start();
    for op in ["|", "&", "^", "+", "-"] {
        if let Some(v) = e.strip_prefix(op) {
            let v = v.trim();
            if v.is_empty() || v.contains('=') || v.contains("->") || v.contains('(') || v.starts_with(op) {
                return None;
            }
            return Some((p.into(), m.into(), op.into(), v.into()));
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let src: String = source.iter().collect();
    let fname: String = name.iter().collect();
    let Some(b) = Body::new(&src, &fname) else { return vec![] };
    // the layouts are read without comments (`/* 0x22 */` beside a member)
    let clean = super::csource::blank(source);
    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen: Vec<String> = vec![];
    for l in b.first..b.last {
        let Some((p, m, op, e)) = rmw(&b.lines[l]) else { continue };
        let Some(ty) = b.type_of(&p) else { continue };
        let Some(record) = ty.strip_suffix('*').map(str::trim) else { continue };
        if !is_ident(record) || ty.matches('*').count() != 1 {
            continue;
        }
        let Some((offset, mty)) = member_of(&clean, record, &m) else { continue };
        if mty.contains('*') {
            continue;
        }
        // the block the statement is in: its opening line and the end of its declarations
        let d = b.depth[l];
        let Some(open) = (b.first.saturating_sub(1)..l).rev().find(|&k| b.low[k] < d || k + 1 == b.first) else { continue };
        let decl_at = b.block_decl_end(open);
        let local = b.fresh("field");
        let ind = indent(&b.lines[l]);
        // the statements the load may move above
        let mut above = vec![l];
        let mut k = l;
        while above.len() <= HOIST && k > open + 1 {
            k -= 1;
            let line = &b.lines[k];
            if line.trim().is_empty() || line == GONE {
                continue;
            }
            if b.depth[k] != d || line.contains('{') || line.contains('}') {
                break;
            }
            match simple_assign(line) {
                Some((lhs, rhs)) if lhs != p && b.locals.iter().any(|v| v.name == lhs) && !mentions_any(&rhs, &p) => above.push(k),
                _ => break,
            }
        }
        let raw = format!("{ind}*({mty} *) ((u8 *) {p} + 0x{offset:X}) = {local};");
        let member = format!("{ind}{p}->{m} = {local};");
        for store in [&raw, &member] {
            for &at in &above {
                let mut lines = b.lines.clone();
                lines[l] = format!("{ind}{local} {op}= {e};\n{store}");
                lines[at] = format!("{}{local} = {p}->{m};\n{}", indent(&b.lines[at]), lines[at]);
                let decl_ind = if decl_at > open { indent(&b.lines[decl_at]) } else { ind.clone() };
                lines[decl_at] = format!("{}\n{decl_ind}{mty} {local};", lines[decl_at]);
                let child = finish(&lines);
                if child != src && !seen.contains(&child) && out.len() < LIMIT {
                    seen.push(child.clone());
                    out.push((cs(FAMILY), cs(&child)));
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "member_rmw_steps.variants" if args.len() == 2 => {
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
        "typedef struct {\n    /* 0x00 */ s32 x, y, z;\n    /* 0x0C */ s16 a[4];\n    s16 dist; s16 b; s16 angle; u16 flags;\n} C;\n",
        "extern s32 G;\n",
        "s32 f(C *cam, s32 mode) {\n",
        "    s32 s0;\n",
        "    s32 s3;\n",
        "    s32 diff;\n",
        "    if (mode) {\n",
        "        s3 = 0;\n",
        "        s0 = 0x3000;\n",
        "        cam->flags |= 0x1000;\n",
        "        diff = (G - cam->angle) & 0xFFF;\n",
        "    }\n",
        "    return s0 + s3 + diff;\n",
        "}\n",
    );

    #[test]
    fn hoists_the_load_and_stores_through_the_offset() {
        let out = run(CAM);
        let want = concat!(
            "    if (mode) {\n",
            "        u16 field;\n",
            "        field = cam->flags;\n",
            "        s3 = 0;\n",
            "        s0 = 0x3000;\n",
            "        field |= 0x1000;\n",
            "        *(u16 *) ((u8 *) cam + 0x1A) = field;\n",
            "        diff = (G - cam->angle) & 0xFFF;\n",
        );
        assert!(out.iter().any(|c| c.contains(want)), "{}", out.join("\n-----\n"));
        assert!(out.iter().any(|c| c.contains("        field |= 0x1000;\n        cam->flags = field;\n")));
        assert_eq!(out.len(), 6);
    }

    #[test]
    fn reads_the_long_form_and_leaves_unknown_records() {
        assert_eq!(rmw("    p->m = p->m & ~4;"), Some(("p".into(), "m".into(), "&".into(), "~4".into())));
        assert_eq!(rmw("    p->m = q->m & 4;"), None);
        assert!(run(&CAM.replace("C *cam", "D *cam")).is_empty());
    }
}
