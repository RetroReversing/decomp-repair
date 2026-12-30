//! record_link_loop: an m2c draft of a free list threaded through a table, unrolled by the compiler into several pointer
//! streams, written back as the loop over the table.
//!
//! ```c
//! v = &D_80000000; a = &D_80000030; b = &D_80000060;      ->    extern Link_D_80000000 D_80000000[64];
//! do { M2C_FIELD(v, M2C_UNK **, 0x10) = a;                      for (link = 0; link < 64; link++) {
//!      M2C_FIELD(v, M2C_UNK **, 0x40) = b;                          D_80000000[link].next = &D_80000000[link + 1];
//!      v += 0x60; a += 0x60; b += 0x60; } while (b != &E);      }
//! D_80000BE0 = 0;                                               D_80000000[63].next = 0;
//! ```
//!
//! Everything is computed from the addresses the names hold, and all of it has to agree: the stores' offsets are one
//! record apart, each stores the start of the record after the one it writes, every stream steps the records of a pass,
//! the end is a whole number of passes away and the lone zero is the last record's link. Then the loop writes the same
//! words the streams did. m2c counts the steps in bytes. Case: an IDO 7.1 -O2 particle free list of 1024 records,
//! 135 after the byte steps were repaired -> 0.
//!
//! No JSON rule: the stride, the offset and the count are differences of addresses.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{re, re_m, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "record_link_loop";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 111,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

/// Every match of `pattern` in `text[from..to]` as (start, end, groups).
fn found(pattern: &str, text: &[char], (from, to): (usize, usize)) -> Vec<(usize, usize, Vec<String>)> {
    re_m(pattern)
        .find_all(&text[from..to])
        .iter()
        .map(|m| {
            let groups = (0..m.len() / 2).map(|k| m[2 * k].zip(m[2 * k + 1]).map_or(String::new(), |(a, b)| text[from + a..from + b].iter().collect())).collect();
            (from + m[0].unwrap(), from + m[1].unwrap(), groups)
        })
        .collect()
}

fn address(name: &str) -> Option<i64> {
    i64::from_str_radix(name.strip_prefix("D_")?, 16).ok().filter(|_| name.len() == 10)
}

fn number(text: &str) -> Option<i64> {
    text.strip_prefix("0x").map_or_else(|| text.parse().ok(), |h| i64::from_str_radix(h, 16).ok())
}

const NUMBER: &str = r"(0x[0-9A-Fa-f]+|\d+)";

fn rewrite(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let (clean, body) = (&part.clean, (part.opening + 1, part.end - 1));
    // the pass: a labelled block that jumps back, or a `do`
    let pass = [
        r"^[ \t]*([A-Za-z_]\w*):\s*\{([^{}]*)\}\s*if\s*\(\s*([A-Za-z_]\w*)\s*!=\s*(?&)(D_[0-9A-F]{8})\s*\)\s*goto\s+\1\s*;[ \t]*\n?",
        r"^[ \t]*()do\s*\{([^{}]*)\}\s*while\s*\(\s*([A-Za-z_]\w*)\s*!=\s*(?&)(D_[0-9A-F]{8})\s*\)\s*;[ \t]*\n?",
    ]
    .iter()
    .find_map(|p| found(p, clean, body).into_iter().next())?;
    let (cursor_end, end) = (pass.2[3].clone(), address(&pass.2[4])?);
    let (mut stores, mut steps, mut via) = (vec![], vec![], None::<String>);
    for line in pass.2[2].split(';').map(str::trim).filter(|l| !l.is_empty()) {
        let text: Text = line.chars().collect();
        let all = (0, text.len());
        if let Some(m) = found(&format!(r"^M2C_FIELD\s*\(\s*([A-Za-z_]\w*)\s*,\s*[A-Za-z_]\w*\s*\*\*\s*,\s*{NUMBER}\s*\)\s*=\s*([A-Za-z_]\w*)$"), &text, all).first() {
            // a cursor stepped before a store names the next record there
            if steps.iter().any(|(c, _): &(String, i64)| *c == m.2[1] || *c == m.2[3]) {
                return None;
            }
            if via.get_or_insert_with(|| m.2[1].clone()) != &m.2[1] {
                return None;
            }
            stores.push((number(&m.2[2])?, m.2[3].clone()));
        } else {
            let m = found(&format!(r"^([A-Za-z_]\w*)\s*\+=\s*{NUMBER}$"), &text, all).into_iter().next()?;
            steps.push((m.2[1].clone(), number(&m.2[2])?));
        }
    }
    let via = via?;
    stores.sort();
    let records = stores.len() as i64;
    if records < 2 || steps.len() != stores.len() + 1 {
        return None;
    }
    // where each cursor starts
    let start = |cursor: &str| -> Option<(usize, usize, String)> {
        let all = found(&format!(r"^[ \t]*{cursor}\s*=\s*(?&)(D_[0-9A-F]{{8}})\s*;[ \t]*\n?"), clean, (body.0, pass.0));
        let [one] = &all[..] else { return None };
        // the body of an unbraced `if` can't be taken out: the `if` would take the next statement
        let before = clean[body.0..one.0].iter().rev().find(|c| !c.is_whitespace());
        before.is_none_or(|c| ";{}".contains(*c)).then(|| (one.0, one.1, one.2[1].clone()))
    };
    let base_name = start(&via)?.2;
    let base = address(&base_name)?;
    let offset = stores[0].0;
    let stride = stores[1].0 - offset;
    let pass_size = records * stride;
    if stride <= 0 || offset % 4 != 0 || stride % 4 != 0 || offset + 4 > stride {
        return None;
    }
    let mut cursors = vec![via.clone()];
    for (k, (at, cursor)) in stores.iter().enumerate() {
        if *at != offset + k as i64 * stride || address(&start(cursor)?.2)? != base + (k as i64 + 1) * stride || cursors.contains(cursor) {
            return None;
        }
        cursors.push(cursor.clone());
    }
    if !cursors.iter().all(|c| steps.iter().any(|s| &s.0 == c && s.1 == pass_size)) {
        return None;
    }
    let ended = address(&start(&cursor_end)?.2)?;
    if !cursors.contains(&cursor_end) || end <= ended || (end - ended) % pass_size != 0 {
        return None;
    }
    let count = (end - ended) / pass_size * records;
    let last = format!("D_{:08X}", base + (count - 1) * stride + offset);
    let zero = found(&format!(r"^([ \t]*){last}\s*=\s*0\s*;"), clean, (pass.1, body.1)).into_iter().next()?;
    let row = format!("Link_{base_name}");
    let (link, counter) = (format!("{base_name}[link]"), "link");
    if !re(&format!(r"\b(?:{row}|{counter})\b")).find_all(clean).is_empty() {
        return None;
    }
    let indent = zero.2[1].clone();
    // the loop stands where the pass did, the zero where it was written
    let mut edits: Vec<Edit> = vec![(
        pass.0,
        pass.1,
        cs(&format!("{indent}for (link = 0; link < {count}; link++) {{\n{indent}    {link}.next = &{base_name}[link + 1];\n{indent}}}\n")),
    )];
    edits.push((zero.0, zero.1, cs(&format!("{}{base_name}[{}].next = 0;", zero.2[1], count - 1))));
    // the cursors are gone: their starts and declarations, and nothing else may name them or the last link
    for cursor in &cursors {
        let (from, to, _) = start(cursor)?;
        edits.push((from, to, vec![]));
        let declared = found(&format!(r"^[ \t]*[A-Za-z_]\w*[ \t]*\**[ \t]*\b{cursor}\s*;[ \t]*\n?"), clean, body).into_iter().next()?;
        edits.push((declared.0, declared.1, vec![]));
        let gone: Vec<(usize, usize)> = edits.iter().map(|e| (e.0, e.1)).collect();
        if re(&format!(r"\b{cursor}\b")).find_all(&clean[..body.1]).iter().any(|m| m[0].unwrap() >= body.0 && !gone.iter().any(|g| (g.0..g.1).contains(&m[0].unwrap()))) {
            return None;
        }
    }
    let body_text: Text = clean[body.0..body.1].to_vec();
    if re(&format!(r"\b{last}\b")).find_all(&body_text).len() != 1 {
        return None;
    }
    // what still names the table: its address, kept in pointers, which now point at records
    let top = (0, part.opening);
    let inside: Vec<(usize, usize)> = edits.iter().map(|e| (e.0, e.1)).collect();
    for m in found(&format!(r"\b{base_name}\b"), clean, body) {
        if inside.iter().any(|g| (g.0..g.1).contains(&m.0)) {
            continue;
        }
        let kept = found(&format!(r"^[ \t]*(D_[0-9A-F]{{8}})\s*=\s*(?&){base_name}\s*;"), clean, body).into_iter().find(|k| (k.0..k.1).contains(&m.0))?;
        let pointer = &kept.2[1];
        edits.push((m.0 - 1, m.1, cs(&base_name)));
        let declared = found(&format!(r"^extern[ \t]+[A-Za-z_]\w*[ \t]*\*[ \t]*{pointer}[ \t]*;"), clean, top).into_iter().next()?;
        edits.push((declared.0, declared.1, cs(&format!("extern {row} *{pointer};"))));
    }
    let declared = found(&format!(r"^extern[ \t]+[A-Za-z_]\w*[ \t]+{base_name}[ \t]*;"), clean, top).into_iter().next()?;
    let tail = stride - offset - 4;
    let mut members = String::new();
    if offset > 0 {
        members.push_str(&format!("    u8 prefix[0x{offset:X}];\n"));
    }
    members.push_str(&format!("    {row} *next;\n"));
    if tail > 0 {
        members.push_str(&format!("    u8 suffix[0x{tail:X}];\n"));
    }
    edits.push((declared.0, declared.1, cs(&format!("extern {row} {base_name}[{count}];"))));
    // the type stands above every declaration that names it
    let first = found(r"^extern\b", clean, top).first()?.0;
    edits.push((first, first, cs(&format!("typedef struct {row} {row};\nstruct {row} {{\n{members}}};\n"))));
    edits.push((body.0, body.0, cs("\n    s32 link;")));
    // the last link's own name is no longer used
    for m in found(&format!(r"^extern[ \t]+[A-Za-z_]\w*[ \t]+{last}[ \t]*;[ \t]*\n?"), clean, top) {
        edits.push((m.0, m.1, vec![]));
    }
    edits.sort_by_key(|e| (e.0, e.1));
    Some(edit(source, &edits))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    rewrite(source, name).map(|child| (cs(FAMILY), child)).into_iter().collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "record_link_loop.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "extern M2C_UNK D_80000000;\nextern M2C_UNK D_80000030;\nextern M2C_UNK D_80000060;\nextern s32 D_80000BE0;\nextern M2C_UNK *D_80000C00;\nextern M2C_UNK D_80000C60;\n\nvoid f(void) {\n    M2C_UNK *var_a0;\n    M2C_UNK *var_a1;\n    M2C_UNK *var_v1;\n\n    var_v1 = &D_80000000;\n    D_80000C00 = &D_80000000;\n    var_a0 = &D_80000030;\n    var_a1 = &D_80000060;\nloop:\n    {\n        M2C_FIELD(var_v1, M2C_UNK **, 0x40) = var_a1;\n        var_a1 += 0x60;\n        M2C_FIELD(var_v1, M2C_UNK **, 0x10) = var_a0;\n        var_a0 += 0x60;\n        var_v1 += 0x60;\n    }\n    if (var_a1 != &D_80000C60) goto loop;\n    D_80000BE0 = 0;\n}\n";

    fn made(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).iter().map(|x| x.1.iter().collect()).collect()
    }

    #[test]
    fn the_streams_become_a_loop_over_the_table() {
        let out = made(SOURCE);
        assert_eq!(out.len(), 1);
        assert!(out[0].starts_with("typedef struct Link_D_80000000 Link_D_80000000;\nstruct Link_D_80000000 {\n    u8 prefix[0x10];\n    Link_D_80000000 *next;\n    u8 suffix[0x1C];\n};\nextern Link_D_80000000 D_80000000[64];\nextern M2C_UNK D_80000030;"), "{}", out[0]);
        assert!(out[0].contains("extern Link_D_80000000 *D_80000C00;\n") && !out[0].contains("D_80000BE0"), "{}", out[0]);
        assert!(out[0].ends_with("void f(void) {\n    s32 link;\n\n    D_80000C00 = D_80000000;\n    for (link = 0; link < 64; link++) {\n        D_80000000[link].next = &D_80000000[link + 1];\n    }\n    D_80000000[63].next = 0;\n}\n"), "{}", out[0]);
    }

    #[test]
    fn every_address_has_to_agree() {
        for (from, to) in [
            ("0x40) = var_a1", "0x44) = var_a1"),
            ("var_a0 = &D_80000030", "var_a0 = &D_80000034"),
            ("var_a1 += 0x60", "var_a1 += 0x30"),
            ("!= &D_80000C60", "!= &D_80000C90"),
            ("D_80000BE0 = 0", "D_80000BE4 = 0"),
            ("    D_80000BE0 = 0;\n", "    D_80000BE0 = 0;\n    g(var_a0);\n"),
        ] {
            assert!(made(&SOURCE.replace(from, to)).is_empty(), "{from}");
        }
    }


    #[test]
    fn a_step_before_the_store_or_a_guarded_start_declines() {
        let early = SOURCE.replace("        M2C_FIELD(var_v1, M2C_UNK **, 0x40) = var_a1;\n        var_a1 += 0x60;\n", "        var_a1 += 0x60;\n        M2C_FIELD(var_v1, M2C_UNK **, 0x40) = var_a1;\n");
        assert_ne!(early, SOURCE);
        assert!(made(&early).is_empty());
        let via = SOURCE.replace("        var_v1 += 0x60;\n", "").replace("    {\n        M2C", "    {\n        var_v1 += 0x60;\n        M2C");
        assert!(made(&via).is_empty());
        assert!(made(&SOURCE.replace("    var_a0 = &D_80000030;", "    if (g())\n    var_a0 = &D_80000030;")).is_empty());
    }
}
