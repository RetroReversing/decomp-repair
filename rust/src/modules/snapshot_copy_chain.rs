//! Take two copies of a local together, before it is overwritten: `z = x; ..; y = z; z = E; x = t;` becomes
//! `y = x; z = y; ..; z = E; x = t;`. cse rewrites the second copy to read `x`, so `y = x` carries an
//! anti-dependence on the later store to `x` and the first scheduler must keep it ahead of that store. Written as
//! `y = z` it depends on `z`'s overwrite instead, and a load can be scheduled above both copies (SN64 GCC 2.8.1 dumps).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{re, re_m, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "snapshot_copy_chain";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 169,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

/// The one integer type `name` is declared with, when its only declaration is a plain (unqualified) local one.
fn local_type(body: &[char], name: &str) -> Option<String> {
    let declaration = re_m(&format!(
        r"(?:^|[;{{])[ \t]*(s32|int|u32)[ \t]+(?:{IDENT}[ \t]*,[ \t]*)*{name}[ \t]*(?:,[ \t]*{IDENT}[ \t]*)*;"
    ));
    let found = declaration.find_all(body);
    // any other `word name` pair is a second declaration (a shadow) or something this does not read
    let pairs = re(&format!(r"\b(?!return\b|else\b|do\b|goto\b)[A-Za-z_]\w*[ \t]+{name}\b")).find_all(body);
    if found.len() != 1
        || pairs.len() > 1
        || re(&format!(r"&[ \t]*\(*[ \t]*{name}\b")).search(body, 0).is_some()
    {
        return None;
    }
    let (start, end) = (found[0][2]?, found[0][3]?);
    Some(body[start..end].iter().collect())
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = part.body();
    if re(r"\b(?:goto|asm|__asm|__asm__|volatile)\b|^[ \t]*#")
        .search(body, 0)
        .is_some()
    {
        return vec![];
    }
    let copy = re(&format!(r"\b({IDENT})[ \t]*=[ \t]*({IDENT})[ \t]*;"));
    let copies: Vec<_> = copy
        .find_all(body)
        .into_iter()
        .filter_map(|hit| {
            let (start, end) = span(&hit, 0);
            // a whole statement: not the tail of `a = b = c;`, nor an unbraced arm
            let before = body[..start].iter().rev().find(|ch| !ch.is_whitespace());
            if !matches!(before, Some(';' | '{' | '}')) {
                return None;
            }
            let left: String = body[hit[2]?..hit[3]?].iter().collect();
            let right: String = body[hit[4]?..hit[5]?].iter().collect();
            Some((start, end, left, right))
        })
        .collect();
    let mut output = Vec::new();
    for (index, (first, first_end, z, x)) in copies.iter().enumerate() {
        for (second, second_end, y, from) in &copies[index + 1..] {
            let between = &body[*first_end..*second];
            if from != z || x == z || y == z || y == x {
                continue;
            }
            // one straight-line run, in which y is not touched and neither x nor z changes
            let changed = |word: &str| {
                re(&format!(
                    r"\b{word}\b[ \t\n]*(?:=(?!=)|(?:[-+*/%&|^]|<<|>>)=|\+\+|--)|(?:\+\+|--)[ \t\n]*{word}\b"
                ))
            };
            if between.iter().any(|ch| matches!(ch, '{' | '}' | ':'))
                || re(r"\b(?:if|else|for|while|do|switch|return|break|continue)\b")
                    .search(between, 0)
                    .is_some()
                || re(&format!(r"\b{y}\b")).search(between, 0).is_some()
                || changed(x).search(between, 0).is_some()
                || changed(z).search(between, 0).is_some()
            {
                continue;
            }
            // only worth offering when both x and z are overwritten later in the same run
            let rest = &body[*second_end..];
            let run = rest
                .iter()
                .position(|ch| matches!(ch, '{' | '}' | ':'))
                .unwrap_or(rest.len());
            if changed(x).search(&rest[..run], 0).is_none()
                || changed(z).search(&rest[..run], 0).is_none()
            {
                continue;
            }
            let ty = local_type(body, x);
            if ty.is_none() || ty != local_type(body, y) || ty != local_type(body, z) {
                continue;
            }
            let base = part.opening + 1;
            output.push((
                cs(FAMILY),
                edit(
                    source,
                    &[
                        (base + first, base + first_end, cs(&format!("{y} = {x}; {z} = {y};"))),
                        (base + second, base + second_end, vec![]),
                    ],
                ),
            ));
        }
    }
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "snapshot_copy_chain.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| {
                tuple(&[s(family), s(child)])
            }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(Obj *o) {\n    s32 x, y, z;\n    s32 t;\n    Part *p;\n    x = o->size;\n    z = x;\n    t = z * turn(1);\n    y = z;\n    z = z * turn(2);\n    x = t;\n    p = o->parts;\n    use(p, x, y, z);\n}\n";

    #[test]
    fn takes_both_copies_before_the_overwrite() {
        let children = variants(&cs(SOURCE), &cs("f"));
        assert_eq!(children.len(), 1);
        let child: String = children[0].1.iter().collect();
        assert!(child.contains("y = x; z = y;\n    t = z * turn(1);"), "{child}");
        assert!(!child.contains("y = z;"));
        assert!(child.contains("z = z * turn(2);\n    x = t;"));
        assert!(variants(&children[0].1, &cs("f")).is_empty());
    }

    #[test]
    fn declines_when_the_value_could_differ() {
        for source in [
            SOURCE.replace("t = z * turn(1);", "t = z * turn(y);"),
            SOURCE.replace("t = z * turn(1);", "z += turn(1);"),
            SOURCE.replace("t = z * turn(1);", "x = turn(1);"),
            SOURCE.replace("t = z * turn(1);", "if (o->size) { t = 1; }"),
            SOURCE.replace("t = z * turn(1);", "turn(&x);"),
            SOURCE.replace("s32 x, y, z;", "s32 x, z;\n    s16 y;"),
            SOURCE.replace("s32 x, y, z;", "volatile s32 x, y, z;"),
            SOURCE.replace("    y = z;", "    if (t)\n    y = z;"),
            SOURCE.replace("    x = t;\n", ""),
        ] {
            assert!(variants(&cs(&source), &cs("f")).is_empty(), "{source}");
        }
    }
}
