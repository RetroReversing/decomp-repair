//! rounded_size_shared_local: every `(X + 1) & ~1` (a size rounded up to even) held in one local set just before the
//! statement that uses it:
//!
//! ```text
//! p = alloc(((a[3] + 1) & ~1) + 0x98);          n = (a[3] + 1) & ~1;
//! ...                                           p = alloc(n + 0x98);
//! tmp = alloc((a[2] + 1) & ~1);            ->   ...
//! read(x, tmp, (a[2] + 1) & ~1, q);             n = (a[2] + 1) & ~1;
//!                                               tmp = alloc(n);
//!                                               read(x, tmp, n, q);
//! ```
//!
//! m2c writes the rounding again inline at each use. GCC 2.7.2 gives a pseudo that is live across a call a saved
//! register in order of priority (refs times log2(refs), over the instructions it lives), so the number of refs a
//! value has decides which of two values gets `$s1` and which `$s2`. One variable written twice (the target's
//! `and $s1,$v0,$s3` in both the first allocation and the second) is a single pseudo with more refs and a longer
//! life than two inline temporaries, and takes the lower saved register; the object pointer then gets the next one.
//! A resource loader (KMC GCC 2.7.2, `-G0 -mips3 -O2 -g`) went 275 -> 160 -> 0 with this and its other steps.
//! Offered when at least two statements round up (the same `X` or different ones), as one shared local and as one local
//! per distinct `X`. `X` is a plain lvalue (no call, no assignment). Proposals; the byte judge decides.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "rounded_size_shared_local";
const LOCAL: &str = "rounded_size";
const TAIL: &str = " + 1) & ~1";
const LIMIT: usize = 4;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 189,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn mentions(s: &str, w: &str) -> bool {
    let b = s.as_bytes();
    let wordc = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    s.match_indices(w).any(|(k, _)| (k == 0 || !wordc(b[k - 1])) && (k + w.len() >= b.len() || !wordc(b[k + w.len()])))
}

/// A plain lvalue: names, members, indexes, a dereference; never a call, an assignment or an increment.
fn plain(x: &str) -> bool {
    !x.is_empty()
        && !x.contains('(')
        && !x.contains('=')
        && !x.contains("++")
        && !x.contains("--")
        && x.chars().all(|c| c.is_ascii_alphanumeric() || "_[]. ->*".contains(c))
}

/// The `(X + 1) & ~1` spans on a line: `(start, end, X)`, outermost first, never overlapping.
fn roundings(line: &str) -> Vec<(usize, usize, String)> {
    let mut out: Vec<(usize, usize, String)> = Vec::new();
    for (k, _) in line.match_indices(TAIL) {
        let bytes = line.as_bytes();
        let mut depth = 0i32;
        let mut open = None;
        for i in (0..k).rev() {
            match bytes[i] {
                b')' => depth += 1,
                b'(' if depth == 0 => {
                    open = Some(i);
                    break;
                }
                b'(' => depth -= 1,
                _ => {}
            }
        }
        let Some(o) = open else { continue };
        let x = &line[o + 1..k];
        if plain(x) {
            // `((X + 1) & ~1) + K`: the grouping parentheses go with the rounding, a call's own do not
            let end = k + TAIL.len();
            let grouped = o > 0 && bytes[o - 1] == b'(' && bytes.get(end) == Some(&b')') && (o < 2 || !(bytes[o - 2].is_ascii_alphanumeric() || bytes[o - 2] == b'_' || bytes[o - 2] == b')'));
            out.push(if grouped { (o - 1, end + 1, x.to_string()) } else { (o, end, x.to_string()) });
        }
    }
    out
}

/// A statement line whose rounding can be set on the line before it.
fn statement(t: &str) -> bool {
    t.ends_with(';') && !["if ", "if(", "for ", "while ", "} ", "else", "do "].iter().any(|p| t.starts_with(p))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body: String = part.body().iter().collect();
    let original: String = source[part.opening + 1..part.end - 1].iter().collect();
    let lines: Vec<&str> = original.split('\n').collect();
    let clean: Vec<&str> = body.split('\n').collect();
    if lines.len() != clean.len() || mentions(&body, LOCAL) || mentions(&body, "rounded_size_2") {
        return vec![];
    }
    // the statement lines that round something, with each rounding's text
    let mut sites: Vec<(usize, Vec<(usize, usize, String)>)> = Vec::new();
    for (k, line) in clean.iter().enumerate() {
        if lines[k] != *line || !statement(line.trim()) {
            continue;
        }
        let r = roundings(line);
        if !r.is_empty() {
            sites.push((k, r));
        }
    }
    if sites.len() < 2 {
        return vec![];
    }
    let mut distinct: Vec<String> = Vec::new();
    for (_, r) in &sites {
        for (_, _, x) in r {
            if !distinct.contains(x) {
                distinct.push(x.clone());
            }
        }
    }
    let mut output = Vec::new();
    for per_value in [false, true] {
        if per_value && distinct.len() < 2 {
            continue;
        }
        let local_of = |x: &str| -> String {
            if !per_value {
                return LOCAL.to_string();
            }
            let i = distinct.iter().position(|d| d == x).unwrap();
            if i == 0 { LOCAL.to_string() } else { format!("{LOCAL}_{}", i + 1) }
        };
        let mut out: Vec<String> = Vec::new();
        for (k, l) in lines.iter().enumerate() {
            if k == 1 {
                let count = if per_value { distinct.len() } else { 1 };
                for i in 0..count {
                    out.push(format!("    s32 {};", if i == 0 { LOCAL.to_string() } else { format!("{LOCAL}_{}", i + 1) }));
                }
            }
            let Some((_, r)) = sites.iter().find(|(s, _)| *s == k) else {
                out.push(l.to_string());
                continue;
            };
            let indent: String = l.chars().take_while(|c| c.is_whitespace()).collect();
            let mut line = l.to_string();
            let mut sets: Vec<String> = Vec::new();
            // later spans first so the earlier offsets stay valid; an outer span swallows the ones inside it
            let mut spans: Vec<&(usize, usize, String)> = r.iter().collect();
            spans.sort_by(|a, b| b.0.cmp(&a.0));
            for (s, e, x) in spans {
                let local = local_of(x);
                let set = format!("{indent}{local} = ({x} + 1) & ~1;");
                if !sets.contains(&set) {
                    sets.insert(0, set);
                }
                line.replace_range(*s..*e, &local);
            }
            out.extend(sets);
            out.push(line);
        }
        let mut child: Vec<char> = source[..part.opening + 1].to_vec();
        child.extend(out.join("\n").chars());
        child.extend(source[part.end - 1..].iter());
        output.push((cs(FAMILY), child));
    }
    output.truncate(LIMIT);
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "rounded_size_shared_local.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, c)| c.iter().collect()).collect()
    }

    const SOURCE: &str = "void f(s32 *a) {\n    void *p;\n    p = alloc(((a[3] + 1) & ~1) + 0x98);\n    if (a[2] != a[3]) {\n        read(p, (a[2] + 1) & ~1);\n    } else {\n        read(p, (a[2] + 1) & ~1);\n    }\n}\n";

    #[test]
    fn one_local_for_every_rounding() {
        let t = texts(SOURCE);
        assert_eq!(t.len(), 2, "{}", t.join("\n--\n"));
        assert_eq!(
            t[0],
            "void f(s32 *a) {\n    s32 rounded_size;\n    void *p;\n    rounded_size = (a[3] + 1) & ~1;\n    p = alloc(rounded_size + 0x98);\n    if (a[2] != a[3]) {\n        rounded_size = (a[2] + 1) & ~1;\n        read(p, rounded_size);\n    } else {\n        rounded_size = (a[2] + 1) & ~1;\n        read(p, rounded_size);\n    }\n}\n"
        );
        assert!(t[1].contains("    s32 rounded_size_2;\n"), "{}", t[1]);
        assert!(t[1].contains("rounded_size_2 = (a[2] + 1) & ~1;"), "{}", t[1]);
    }

    #[test]
    fn declines_one_site_or_a_call_inside() {
        assert!(texts("void f(s32 *a) {\n    p = alloc((a[3] + 1) & ~1);\n}\n").is_empty());
        // a call inside the rounded value is not a plain lvalue: only one site is left
        assert!(texts(&SOURCE.replace("((a[3] + 1) & ~1) + 0x98", "(g(a) + 1) & ~1").replace("(a[2] + 1) & ~1);\n    } else", "(g(a) + 1) & ~1);\n    } else")).is_empty());
    }
}
