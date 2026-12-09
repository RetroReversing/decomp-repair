//! byte_walk_record_index: m2c's walk of a byte cursor over small records (`i = 0; p = u.bytes; do { ((R *) p)->m0 =
//! a; ...; i += 1; p += 4; } while (i < 4U);`) written as a counted `for` over the records, indexed by the counter.
//! When the cursor starts at a byte-array member of a union local, the union gets a member that is the array of
//! records (`R recs[4];`) and the loop writes `u.recs[i].m0`, as the game's union did.
//!
//! The case (SN64 GCC 2.8.1, `-O2`, a 1,060-instruction N64 frame update, 2970 -> 910): two colour fills of a four-entry
//! RGBA array in a union with a vector. The cursor took a register the target never spends and the cast form
//! (`((R *) u.bytes)[i].m0`) moved the union to another frame slot (1982); the union member is what matched.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "byte_walk_record_index",
    families: &["byte_walk_record_index"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "byte_walk_record_index";

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(t: &str) -> bool {
    !t.is_empty() && !t.chars().next().unwrap().is_ascii_digit() && t.chars().all(is_ident_char)
}

fn count(text: &str, word: &str) -> usize {
    let b = text.as_bytes();
    text.match_indices(word)
        .filter(|(s, _)| {
            let e = s + word.len();
            (*s == 0 || !is_ident_char(b[s - 1] as char)) && (e >= b.len() || !is_ident_char(b[e] as char))
        })
        .count()
}

fn strip<'a>(t: &'a str, pre: &str, post: &str) -> Option<&'a str> {
    t.trim().strip_prefix(pre)?.strip_suffix(post)
}

struct Walk {
    first: usize,
    last: usize,
    counter: String,
    base: String,
    rec: String,
    limit: String,
    stores: Vec<(String, String)>,
    indent: String,
}

fn walks(lines: &[&str], text: &str) -> Vec<Walk> {
    let mut out = vec![];
    for n in 0..lines.len().saturating_sub(6) {
        let go = (|| -> Option<Walk> {
            let (i, zero) = strip(lines[n], "", ";")?.split_once(" = ")?;
            let (p, base) = strip(lines[n + 1], "", ";")?.split_once(" = ")?;
            if zero != "0" || !is_ident(i) || !is_ident(p) || lines[n + 2].trim() != "do {" {
                return None;
            }
            let mut k = n + 3;
            let mut stores = vec![];
            let mut rec = None;
            while k < lines.len() {
                let t = lines[k].trim();
                // `(((R *) p)->m) = v;` or `((R *) p)->m = v;`
                let Some((lhs, v)) = t.strip_suffix(';').and_then(|t| t.split_once(" = ")) else { break };
                let lhs = lhs.trim();
                let lhs = lhs.strip_prefix('(').and_then(|l| l.strip_suffix(')')).filter(|l| l.starts_with("((")).unwrap_or(lhs);
                let Some(inner) = lhs.strip_prefix("((") else { break };
                let Some((ty, rest)) = inner.split_once(" *) ") else { break };
                let Some(field) = rest.strip_prefix(&format!("{p})->")) else { break };
                if !is_ident(ty) || !is_ident(field) || rec.as_deref().map_or(false, |r: &str| r != ty) {
                    return None;
                }
                rec = Some(ty.to_string());
                stores.push((field.to_string(), v.to_string()));
                k += 1;
            }
            let step_i = strip(lines.get(k)?, "", ";")?;
            let step_p = strip(lines.get(k + 1)?, "", ";")?;
            let back = strip(lines.get(k + 2)?, "} while (", ");")?;
            let (bi, limit) = back.split_once(" < ")?;
            let limit = limit.trim_end_matches(['U', 'u']);
            if stores.is_empty() || step_i != format!("{i} += 1") || !step_p.starts_with(&format!("{p} += ")) || bi != i
                || !limit.chars().all(|c| c.is_ascii_alphanumeric()) || limit.is_empty()
            {
                return None;
            }
            // the cursor is used nowhere else: its declaration, the set, the stores and the step
            if count(text, p) != stores.len() + 3 {
                return None;
            }
            let indent: String = lines[n].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
            Some(Walk { first: n, last: k + 2, counter: i.to_string(), base: base.to_string(), rec: rec?, limit: limit.to_string(), stores, indent })
        })();
        if let Some(w) = go {
            out.push(w);
        }
    }
    out
}

/// The union local `u` of `u.m`: the line index of its closing `} u;`.
fn union_close(lines: &[&str], base: &str) -> Option<usize> {
    let (u, _) = base.split_once('.')?;
    if !is_ident(u) {
        return None;
    }
    let close = lines.iter().position(|l| l.trim() == format!("}} {u};"))?;
    let open = (0..close).rev().find(|&k| lines[k].trim().ends_with('{'))?;
    lines[open].trim().starts_with("union").then_some(close)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = find(source, name) else { return vec![] };
    let src: String = source.iter().collect();
    let pre: String = source[..s].iter().collect();
    let text: String = source[s..e.min(source.len())].iter().collect();
    let post: String = source[e.min(source.len())..].iter().collect();
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let found = walks(&lines, &text);
    if found.is_empty() {
        return vec![];
    }
    let mut out_lines: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    // union members to add: (closing line, record type, count) -> member name
    let mut members: Vec<(usize, String, String, String)> = vec![];
    for w in found.iter() {
        let access = if let Some(close) = union_close(&lines, &w.base) {
            let (u, _) = w.base.split_once('.').unwrap();
            let existing = members.iter().find(|(c, r, l, _)| *c == close && *r == w.rec && *l == w.limit).map(|m| m.3.clone());
            let member = existing.unwrap_or_else(|| {
                let mut m = "recs".to_string();
                let mut k = 2;
                while count(&text, &m) > 0 || members.iter().any(|x| x.3 == m) {
                    m = format!("recs{k}");
                    k += 1;
                }
                members.push((close, w.rec.clone(), w.limit.clone(), m.clone()));
                m
            });
            format!("{u}.{member}[{}]", w.counter)
        } else {
            format!("(({} *) {})[{}]", w.rec, w.base, w.counter)
        };
        let ind = &w.indent;
        let mut new = format!("{ind}for ({c} = 0; {c} < {l}; {c}++) {{\n", c = w.counter, l = w.limit);
        for (f, v) in &w.stores {
            new.push_str(&format!("{ind}    {access}.{f} = {v};\n"));
        }
        new.push_str(&format!("{ind}}}\n"));
        out_lines[w.first] = new;
        for k in w.first + 1..=w.last {
            out_lines[k].clear();
        }
    }
    for (close, rec, limit, member) in &members {
        let ind: String = lines[*close].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let added = out_lines[*close].strip_suffix(lines[*close]).unwrap_or("").to_string();
        out_lines[*close] = format!("{added}{ind}    {rec} {member}[{limit}];\n{}", lines[*close]);
    }
    let whole = format!("{pre}{}{post}", out_lines.concat());
    if whole == src {
        return vec![];
    }
    vec![(cs(FAMILY), cs(&whole))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_walk_record_index.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const SRC: &str = "void f(void) {\n    union {\n        Vec step;\n        u8 colors[16];\n    } sp30;\n    u8 *p;\n    u32 i;\n    i = 0;\n    p = sp30.colors;\n    do {\n        (((Rgba *) p)->m0) = 0xFF;\n        (((Rgba *) p)->m3) = 0x80;\n        i += 1;\n        p += 4;\n    } while (i < 4U);\n    g(sp30.colors);\n}\n";

    #[test]
    fn indexes_a_union_member_of_records() {
        let k = kids(SRC);
        assert_eq!(k.len(), 1);
        assert!(k[0].contains("        u8 colors[16];\n        Rgba recs[4];\n    } sp30;\n"), "{}", k[0]);
        assert!(k[0].contains("    for (i = 0; i < 4; i++) {\n        sp30.recs[i].m0 = 0xFF;\n        sp30.recs[i].m3 = 0x80;\n    }\n    g(sp30.colors);"), "{}", k[0]);
    }

    #[test]
    fn a_plain_array_base_is_cast() {
        let src = SRC.replace("p = sp30.colors;", "p = buf;");
        let k = kids(&src);
        assert!(k[0].contains("((Rgba *) buf)[i].m0 = 0xFF;"), "{}", k[0]);
    }

    #[test]
    fn a_cursor_read_after_the_loop_is_left_alone() {
        assert!(kids(&SRC.replace("g(sp30.colors);", "g(p);")).is_empty());
    }
}
