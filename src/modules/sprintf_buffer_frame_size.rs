//! A word local a draft declares for the address handed to `sprintf` (`s32 sp58; sprintf(&sp58, ..)`) is a text
//! buffer: it is declared below the register locals as `char sp58[N]`, `N` read from the frame, with the other
//! stack locals after it. At IDO -O1 homes follow declaration order from the top of the frame, register locals
//! included, each by its width; the buffer ends where the register locals' homes begin. Case: a 315-instruction N64
//! panel drawer (ido-5.3 -O1), 23 -> 0.
//!
//! One child leaves a word between the buffer and the next local (`s32 pad;`), one does not.
//!
//! Why not a JSON rule: the size is arithmetic on the frame and the widths of every register local, which a rule's
//! template cannot work out.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};
use crate::pyre::Regex;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "sprintf_buffer_frame_size",
    families: &["sprintf_buffer_frame_size"],
    needs: &["source", "name", "asm"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "sprintf_buffer_frame_size";

fn captures(pattern: &str, text: &str) -> Option<Vec<String>> {
    let chars = cs(text);
    let m = Regex::new(&cs(pattern), 0).ok()?.search(&chars, 0)?;
    Some(
        (1..m.len() / 2)
            .map(|i| match (m[2 * i], m[2 * i + 1]) {
                (Some(a), Some(b)) => chars[a..b].iter().collect(),
                _ => String::new(),
            })
            .collect(),
    )
}

/// A scalar or pointer declaration line: (register, width, name).
fn declaration(line: &str) -> Option<(bool, i64, String)> {
    let m = captures(r"^\s*(register\s+)?(?:(?:struct|unsigned|signed)\s+)?(\w+)(\s+|\s*\*+\s*)(\w+);\s*$", line)?;
    if ["return", "goto"].contains(&m[1].as_str()) {
        return None;
    }
    let width = if m[2].contains('*') {
        4
    } else {
        match m[1].as_str() {
            "s8" | "u8" | "char" => 1,
            "s16" | "u16" | "short" => 2,
            "s32" | "u32" | "int" | "long" | "f32" | "float" => 4,
            _ => return None,
        }
    };
    Some((!m[0].is_empty(), width, m[3].clone()))
}

/// The bytes the function's frame takes.
fn frame(asm: &str) -> Option<i64> {
    let m = captures(r"addiu\s+\$sp, \$sp, -(0x[0-9A-Fa-f]+|\d+)", asm)?;
    match m[0].strip_prefix("0x") {
        Some(hex) => i64::from_str_radix(hex, 16).ok(),
        None => m[0].parse().ok(),
    }
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body: String = part.source[part.opening..part.end].iter().collect();
    let Some(top) = frame(&asm.iter().collect::<String>()) else { return vec![] };
    let Some(m) = captures(r"\bsprintf\(&(sp([0-9A-F]+)),", &body) else { return vec![] };
    let (buffer, Ok(home)) = (m[0].clone(), i64::from_str_radix(&m[1], 16)) else { return vec![] };

    let lines: Vec<&str> = body.lines().collect();
    let declared: Vec<(usize, (bool, i64, String))> =
        lines.iter().enumerate().filter_map(|(i, l)| declaration(l).map(|d| (i, d))).collect();
    let Some((own, _)) = declared.iter().find(|(_, d)| d.2 == buffer && !d.0 && d.1 == 4) else { return vec![] };
    let Some(last) = declared.iter().filter(|(_, d)| d.0).map(|(i, _)| *i).max() else { return vec![] };
    // the homes of the register locals, from the top down
    let mut at = top;
    for (_, (register, width, _)) in &declared {
        if *register {
            at = (at - width) / width * width;
        }
    }
    let size = at / 4 * 4 - home;
    // every other mention takes the address
    let address = format!("&{buffer}");
    let mentions = Regex::new(&cs(&format!(r"\b{buffer}\b")), 0).map_or(0, |r| r.find_all(&cs(&body)).len());
    if !(4..=0x400).contains(&size) || mentions != 1 + body.matches(&address).count() {
        return vec![];
    }

    let others: Vec<usize> = declared.iter().filter(|(i, d)| *i < last && !d.0 && d.2 != buffer).map(|(i, _)| *i).collect();
    let pad: String = lines[*own].chars().take_while(|c| c.is_whitespace()).collect();
    let mut out = vec![];
    for padded in [true, false] {
        if padded && declared.iter().any(|(_, d)| d.2 == "pad") {
            continue;
        }
        let mut text: Vec<String> = vec![];
        for (i, line) in lines.iter().enumerate() {
            if i != *own && !others.contains(&i) {
                text.push(line.replace(&address, &buffer));
            }
            if i == last {
                text.push(format!("{pad}char {buffer}[{size}];"));
                if padded {
                    text.push(format!("{pad}s32 pad;"));
                }
                text.extend(others.iter().map(|&j| lines[j].to_string()));
            }
        }
        let mut child = part.source[..part.opening].to_vec();
        child.extend(text.join("\n").chars());
        if body.ends_with('\n') {
            child.push('\n');
        }
        child.extend_from_slice(&part.source[part.end..]);
        out.push((cs(FAMILY), child));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sprintf_buffer_frame_size.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(void) {
    s32 total;
    s32 sp58;
    register u8 *temp_s0;
    register s8 var_s1;
    register s8 var_s2;
    register s32 var_s3;
    register u16 var_s4;
    register u16 var_s5;
    register u16 temp_s6;
    register s8 row;

    sprintf(&sp58, \"A\");
    total = width(&sp58);
}
";

    #[test]
    fn the_buffer_ends_where_the_register_homes_begin() {
        let got = variants(&cs(SOURCE), &cs("f"), &cs("addiu $sp, $sp, -0x78\n"));
        assert_eq!(got.len(), 2);
        let first: String = got[0].1.iter().collect();
        assert!(first.contains("    register s8 row;\n    char sp58[12];\n    s32 pad;\n    s32 total;\n\n    sprintf(sp58, \"A\");\n    total = width(sp58);\n}\n"), "{first}");
        assert!(!first.contains("s32 sp58;"));
        assert!(variants(&cs(&SOURCE.replace("total = width(&sp58);", "total = sp58;")), &cs("f"), &cs("addiu $sp, $sp, -0x78\n")).is_empty());
    }
}
