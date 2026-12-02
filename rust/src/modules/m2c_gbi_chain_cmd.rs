//! Rust-only repair: an m2c display-list chain (a cursor copy, `+ 8` temporaries, `M2C_FIELD(t, s32 *, k) = word;`
//! stores and the global written back between them) collapsed into one `CMD(G++, w0, w1);` per command.
//!
//! ```text
//! void *first = gDisplayListPtr;                      CMD(gDisplayListPtr++, 0xE3000A01, 0);
//! temp_v0 = first + 8;                                CMD(gDisplayListPtr++, 0xD9C0F9FA, 0);
//! M2C_FIELD(first, s32 *, 0) = 0xE3000A01;       ->   ...
//! M2C_FIELD(first, s32 *, 4) = 0;
//! gDisplayListPtr = temp_v0; ...
//! ```
//!
//! m2c writes the scheduled stores of a post-incremented Gfx cursor as a chain of byte-offset temporaries. The chain
//! keeps the temporaries live and orders the stores as m2c read them, so register allocation and the cursor writes
//! differ from the original's `gSP...(gDisplayListPtr++, ...)` macros. Here the chain is simulated (each temporary's
//! offset from the cursor's value at the start of the chain), and when the words fill whole commands `0..8n` and the
//! global ends at `+8n`, the chain becomes `n` `CMD` statements over a two-word `GfxCmd` record. The extern of the cursor
//! is retyped `GfxCmd *` and the record and macro are declared before it unless the source already has them. A 2,433
//! instruction SN GCC 2.8.1 N64 menu renderer went from 5731 to 4076 with its six-command chain rewritten so.
//! Proposals; the byte judge decides.
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "m2c_gbi_chain_cmd",
    families: &["m2c_gbi_chain_cmd"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "m2c_gbi_chain_cmd";
const LIMIT: usize = 6;

fn is_ident(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some(ch) if ch.is_ascii_alphabetic() || ch == '_') && c.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

fn number(s: &str) -> Option<i64> {
    let s = s.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()
    } else {
        s.parse().ok()
    }
}

/// `name` or `name + k`: (name, k).
fn base_plus(s: &str) -> Option<(String, i64)> {
    let s = s.trim();
    if let Some((a, b)) = s.split_once('+') {
        let a = a.trim();
        return if is_ident(a) { Some((a.to_string(), number(b)?)) } else { None };
    }
    if is_ident(s) { Some((s.to_string(), 0)) } else { None }
}

/// The cursor globals: `extern void *G;` (or `s32 *`, `u32 *`, `M2C_UNK *`), with their line index.
fn cursors(lines: &[&str]) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        let t = l.trim();
        for ty in ["void", "s32", "u32", "M2C_UNK"] {
            if let Some(rest) = t.strip_prefix("extern ").and_then(|r| r.strip_prefix(ty)) {
                if let Some(name) = rest.trim().strip_prefix('*').and_then(|r| r.strip_suffix(';')) {
                    if is_ident(name.trim()) {
                        out.push((i, name.trim().to_string()));
                    }
                }
            }
        }
    }
    out
}

enum Step {
    Copy(String, String, i64),  // local = base + k
    Write(String, i64),         // G = base + k
    Store(String, i64, String), // M2C_FIELD(base, T, k) = value
}

fn parse(line: &str, g: &str) -> Option<Step> {
    let t = line.trim();
    let t = t.strip_suffix(';')?;
    if let Some(rest) = t.strip_prefix("M2C_FIELD(") {
        let (inner, value) = rest.split_once(") = ")?;
        let parts: Vec<&str> = inner.split(',').map(|p| p.trim()).collect();
        if parts.len() != 3 || !["s32 *", "u32 *", "M2C_UNK *", "s32*", "u32*"].contains(&parts[1]) || !is_ident(parts[0]) {
            return None;
        }
        return Some(Step::Store(parts[0].to_string(), number(parts[2])?, value.trim().to_string()));
    }
    let (lhs, rhs) = t.split_once(" = ")?;
    let lhs = lhs.trim().trim_start_matches("void *").trim();
    if !is_ident(lhs) {
        return None;
    }
    let (b, k) = base_plus(rhs)?;
    if lhs == g { Some(Step::Write(b, k)) } else { Some(Step::Copy(lhs.to_string(), b, k)) }
}

/// Each chain: (first line, line after the last, the CMD lines).
fn chains(lines: &[&str], g: &str) -> Vec<(usize, usize, Vec<String>)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let mut off: BTreeMap<String, i64> = BTreeMap::new();
        let mut cur = 0i64;
        let mut words: BTreeMap<i64, String> = BTreeMap::new();
        let mut writes = 0;
        let mut j = i;
        while j < lines.len() {
            let Some(step) = parse(lines[j], g) else { break };
            let value = |b: &String, off: &BTreeMap<String, i64>| if b == g { Some(cur) } else { off.get(b).copied() };
            match step {
                Step::Copy(l, b, k) => match value(&b, &off) { Some(v) => { off.insert(l, v + k); } None => break },
                Step::Write(b, k) => match value(&b, &off) { Some(v) => { cur = v + k; writes += 1; } None => break },
                Step::Store(b, k, v) => match value(&b, &off) {
                    Some(o) if !words.contains_key(&(o + k)) => { words.insert(o + k, v); }
                    _ => break,
                },
            }
            j += 1;
        }
        let n = words.len() as i64 / 2;
        let whole = n >= 2 && words.len() % 2 == 0 && writes > 0 && cur == 8 * n && (0..2 * n).all(|w| words.contains_key(&(4 * w)));
        if whole {
            let indent: String = lines[i].chars().take_while(|c| c.is_whitespace()).collect();
            let cmds = (0..n).map(|c| format!("{indent}CMD({g}++, {}, {});", words[&(8 * c)], words[&(8 * c + 4)])).collect();
            out.push((i, j, cmds));
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

const DECL: &str = "typedef struct { u32 w0; u32 w1; } GfxCmd;\n#define CMD(pkt, a, b) { GfxCmd *_g = (GfxCmd *)(pkt); _g->w0 = (a); _g->w1 = (b); }";

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Text, Text)> {
    let text: String = source.iter().collect();
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = Vec::new();
    for (decl, g) in cursors(&lines) {
        let found = chains(&lines, &g);
        if found.is_empty() {
            continue;
        }
        let mut new: Vec<String> = Vec::new();
        let mut k = 0;
        let mut idx = 0;
        while idx < lines.len() {
            if k < found.len() && idx == found[k].0 {
                new.extend(found[k].2.iter().cloned());
                idx = found[k].1;
                k += 1;
                continue;
            }
            if idx == decl {
                if !text.contains("GfxCmd;") && !text.contains("#define CMD(") {
                    new.push(DECL.to_string());
                }
                new.push(format!("extern GfxCmd *{g};"));
            } else {
                new.push(lines[idx].to_string());
            }
            idx += 1;
        }
        out.push((cs(FAMILY), cs(&new.join("\n"))));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "m2c_gbi_chain_cmd.variants" || a.len() < 2 {
        return None;
    }
    let v = variants(&text(a[0]), &text(a[1]));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "extern void *gDisplayListPtr;\nvoid func(void) {\n    void *temp_v0_3;\n    void *temp_v1;\n    if (x) {\n        void *first = gDisplayListPtr;\n        temp_v0_3 = first + 8;\n        M2C_FIELD(first, s32 *, 0) = 0xE3000A01;\n        M2C_FIELD(first, s32 *, 4) = 0;\n        temp_v1 = temp_v0_3 + 8;\n        M2C_FIELD(temp_v0_3, s32 *, 0) = 0xD9C0F9FA;\n        gDisplayListPtr = temp_v0_3;\n        gDisplayListPtr = temp_v1;\n        M2C_FIELD(temp_v0_3, s32 *, 4) = 0;\n        M2C_FIELD(temp_v0_3, s32 *, 8) = 0xE7000000;\n        M2C_FIELD(temp_v1, s32 *, 4) = -1;\n        gDisplayListPtr = temp_v0_3 + 0x10;\n        bar();\n    }\n}\n";

    fn children(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn collapses_the_chain_into_commands() {
        let found = children(SOURCE);
        assert_eq!(found.len(), 1);
        let c = &found[0];
        assert!(c.contains("extern GfxCmd *gDisplayListPtr;"));
        assert!(c.contains("#define CMD("));
        assert!(c.contains("    if (x) {\n        CMD(gDisplayListPtr++, 0xE3000A01, 0);\n        CMD(gDisplayListPtr++, 0xD9C0F9FA, 0);\n        CMD(gDisplayListPtr++, 0xE7000000, -1);\n        bar();"));
        assert!(!c.contains("M2C_FIELD"));
    }

    #[test]
    fn not_when_a_word_is_missing_or_the_cursor_ends_elsewhere() {
        assert!(children(&SOURCE.replace("        M2C_FIELD(temp_v1, s32 *, 4) = -1;\n", "")).is_empty());
        assert!(children(&SOURCE.replace("temp_v0_3 + 0x10;", "temp_v0_3 + 8;")).is_empty());
        assert!(children(&SOURCE.replace("extern void *gDisplayListPtr;", "")).is_empty());
    }
}
