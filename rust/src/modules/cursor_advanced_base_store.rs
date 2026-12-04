//! Rust-only repair: a display-list word m2c addressed through the cursor after it had already been advanced, written
//! through the command's own pointer.
//!
//! ```text
//! gDisplayListPtr = temp_v0 + 8;                    gDisplayListPtr = temp_v0 + 8;
//! M2C_FIELD(gDisplayListPtr, s32 *, 8) = 0xE200001C; -> M2C_FIELD(temp_v0, s32 *, 0) = 0xE200001C;
//! M2C_FIELD(temp_v0, s32 *, 4) = 0x552048;           M2C_FIELD(temp_v0, s32 *, 4) = 0x552048;
//! ```
//!
//! m2c sometimes names a command's first word as `cursor + K` just after it wrote the cursor back as `base + K`: the
//! store lands one command too far (`base + 2K`), where the target writes `0(base)`. The same happens when the cursor
//! is set from a local that was itself `base + K` (`temp_v0 = temp_t2 + 8; ...; gDisplayListPtr = temp_v0;
//! M2C_FIELD(gDisplayListPtr, s32 *, 8) = ...`, the target's `0(temp_t2)`). An SN GCC 2.8.1 N64 object renderer of
//! 3,047 instructions had seven of the first shape and three of the second; this family's all-sites child reaches
//! nine of them (the tenth store sits after two clamps, not right after the cursor write) and took it from 101040 to
//! 96815 (99302 to 95077 under -mfp32). One child fixes every site, then each site alone. Proposals; the byte judge
//! decides.
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "cursor_advanced_base_store",
    families: &["cursor_advanced_base_store"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "cursor_advanced_base_store";
const LIMIT: usize = 12;

fn number(t: &[char]) -> Option<i64> {
    let s: String = t.iter().collect();
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()
    } else {
        s.parse().ok()
    }
}

/// The base `Y` of the last `name = Y + k;` before `before`, when `k` is `step`.
fn earlier_base(source: &[char], name: &[char], before: usize, step: i64) -> Option<Text> {
    let pattern = re(r"([A-Za-z_]\w*) = ([A-Za-z_]\w*) \+ (0[xX][0-9a-fA-F]+|\d+);");
    let mut found = None;
    for m in finditer(&pattern, source, 0, before) {
        if group(source, &m, 1) == name && number(group(source, &m, 3)) == Some(step) {
            let (s, _) = span(&m, 0);
            if s == 0 || !(source[s - 1].is_alphanumeric() || source[s - 1] == '_') {
                found = Some(group(source, &m, 2).to_vec());
            }
        }
    }
    found
}

/// Each site: the span of `M2C_FIELD(G, T, K)` and its replacement `M2C_FIELD(Y, T, 0)`.
fn sites(source: &[char]) -> Vec<(usize, usize, Text)> {
    let pattern = re_m(
        r"^[ \t]*([A-Za-z_]\w*) = ([A-Za-z_]\w*)(?: \+ (0[xX][0-9a-fA-F]+|\d+))?;\n[ \t]*(M2C_FIELD\(([A-Za-z_]\w*), ([^,()]+), (0[xX][0-9a-fA-F]+|\d+)\)) = ",
    );
    let mut out = Vec::new();
    for m in finditer(&pattern, source, 0, source.len()) {
        let cursor = group(source, &m, 1);
        if group(source, &m, 5) != cursor {
            continue;
        }
        let Some(step) = number(group(source, &m, 7)) else { continue };
        if step <= 0 {
            continue;
        }
        let assigned = group(source, &m, 2);
        let base = match m[6] {
            Some(_) => {
                if number(group(source, &m, 3)) != Some(step) {
                    continue;
                }
                assigned.to_vec()
            }
            None => {
                if assigned == cursor {
                    continue;
                }
                let (s, _) = span(&m, 0);
                match earlier_base(source, assigned, s, step) {
                    Some(base) => base,
                    None => continue,
                }
            }
        };
        let (fs, fe) = span(&m, 4);
        let mut text = cs("M2C_FIELD(");
        text.extend_from_slice(&base);
        text.extend_from_slice(&cs(", "));
        text.extend_from_slice(group(source, &m, 6));
        text.extend_from_slice(&cs(", 0)"));
        out.push((fs, fe, text));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

fn apply(source: &[char], chosen: &[&(usize, usize, Text)]) -> Text {
    let mut text = source.to_vec();
    let mut order: Vec<&&(usize, usize, Text)> = chosen.iter().collect();
    order.sort_by(|a, b| b.0.cmp(&a.0));
    for (s, e, r) in order {
        text.splice(*s..*e, r.iter().cloned());
    }
    text
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Text, Text)> {
    let found = sites(source);
    let mut out = Vec::new();
    if found.len() > 1 {
        let all: Vec<&(usize, usize, Text)> = found.iter().collect();
        out.push((cs(FAMILY), apply(source, &all)));
    }
    for site in &found {
        out.push((cs(FAMILY), apply(source, &[site])));
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "cursor_advanced_base_store.variants" || a.len() < 2 {
        return None;
    }
    let v = variants(&text(a[0]), &text(a[1]));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void func(void) {\n    void *temp_v0;\n    void *temp_t2;\n    void *temp_v1;\n    temp_v1 = gDisplayListPtr;\n    temp_v0 = gDisplayListPtr + 8;\n    M2C_FIELD(temp_v1, s32 *, 0) = 0xE7000000;\n    gDisplayListPtr = temp_v0 + 8;\n    M2C_FIELD(gDisplayListPtr, s32 *, 8) = 0xE200001C;\n    M2C_FIELD(temp_v0, s32 *, 4) = 0x552048;\n    temp_t2 = gDisplayListPtr + 8;\n    temp_v0 = temp_t2 + 8;\n    gDisplayListPtr = temp_v0;\n    M2C_FIELD(gDisplayListPtr, s32 *, 8) = 0xD9C0F9FA;\n    M2C_FIELD(temp_t2, s32 *, 4) = 0;\n}\n";

    fn children(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn writes_each_word_at_its_command_base() {
        let found = children(SOURCE);
        assert_eq!(found.len(), 3);
        assert!(found[0].contains("gDisplayListPtr = temp_v0 + 8;\n    M2C_FIELD(temp_v0, s32 *, 0) = 0xE200001C;"));
        assert!(found[0].contains("gDisplayListPtr = temp_v0;\n    M2C_FIELD(temp_t2, s32 *, 0) = 0xD9C0F9FA;"));
        assert!(found[1].contains("M2C_FIELD(temp_v0, s32 *, 0) = 0xE200001C;") && found[1].contains("M2C_FIELD(gDisplayListPtr, s32 *, 8) = 0xD9C0F9FA;"));
        assert!(found[2].contains("M2C_FIELD(gDisplayListPtr, s32 *, 8) = 0xE200001C;") && found[2].contains("M2C_FIELD(temp_t2, s32 *, 0) = 0xD9C0F9FA;"));
    }

    #[test]
    fn not_for_another_offset_or_pointer() {
        assert!(children(&SOURCE.replace("8) = 0xE200001C", "4) = 0xE200001C").replace("temp_v0;\n    M2C_FIELD(gDisplayListPtr, s32 *, 8)", "temp_v0;\n    M2C_FIELD(gDisplayListPtr, s32 *, 4)")).is_empty());
        assert!(children(&SOURCE.replace("M2C_FIELD(gDisplayListPtr, s32 *, 8)", "M2C_FIELD(other, s32 *, 8)")).is_empty());
    }
}
