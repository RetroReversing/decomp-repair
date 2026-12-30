//! statement_loads_after_call: loads m2c wrote above a call, moved below it where the target makes them there.
//!
//! ```text
//! a = M2C_FIELD(p, u16 *, 0x76);          v = g(x);
//! v = g(x) - a;                     ->    a = M2C_FIELD(p, u16 *, 0x76);
//!                                         v -= a;
//! ```
//!
//! A call may write what a pointer reaches, so the move keeps the program only when the listing has each load after the
//! one `jal` of the callee (past its delay slot, before the next call) and none before it. No JSON rule: the loads are a
//! run of any length, each matched to its own instruction.
use super::integer_repair_support::view;
use super::pattern_repairs::re;
use super::statement_across_call::after_call_children;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "statement_loads_after_call";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &["statement_sink_past_call"],
    needs: &["source", "name", "header", "asm"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

/// The listing's instructions as `op operands`, comments and labels dropped.
pub(crate) fn instructions(asm: &str) -> Vec<String> {
    asm.lines()
        .map(|l| l.rsplit("*/").next().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty() && !l.ends_with(':') && !l.starts_with('.') && !["glabel", "endlabel", "nonmatching"].iter().any(|w| l.starts_with(w)))
        .collect()
}

/// The target's instruction for `x = M2C_FIELD(base, T *, K);`: its mnemonic and offset.
fn wanted(statement: &str) -> Option<(&'static str, u64)> {
    let value = statement.split_once(" = ")?.1.trim().strip_suffix(';')?;
    let inner = value.strip_prefix("M2C_FIELD(")?.strip_suffix(')')?;
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    if parts.len() != 3 || inner.contains('(') {
        return None;
    }
    let kind: String = parts[1].strip_suffix('*')?.split_whitespace().collect();
    let op = match kind.as_str() {
        "u8" => "lbu",
        "s8" => "lb",
        "u16" => "lhu",
        "s16" => "lh",
        "s32" | "u32" => "lw",
        "f32" => "lwc1",
        k if k.ends_with('*') => "lw",
        _ => return None,
    };
    let at = match parts[2].strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16).ok()?,
        None => parts[2].parse().ok()?,
    };
    Some((op, at))
}

fn loads_there(code: &[String], op: &str, at: u64) -> bool {
    let hex = format!("0x{at:X}");
    let zero = if at == 0 { "|0" } else { "" };
    let pattern = re(&format!(r"^{op} \$\w+, (?:{hex}{zero})\(\$(?!sp\))\w+\)$"));
    code.iter().any(|i| pattern.search(&cs(i), 0).is_some())
}

/// Whether the target makes every one of `loads` after its one call of `callee`, and none of them before it.
fn after(code: &[String], callee: &str, loads: &[String]) -> bool {
    let calls: Vec<usize> = (0..code.len()).filter(|&i| code[i] == format!("jal {callee}")).collect();
    let [call] = calls[..] else { return false };
    let is_call = |i: &&String| i.starts_with("jal ") || i.starts_with("jalr ");
    let from = code[..call].iter().rposition(|i| is_call(&i)).map_or(0, |p| p + 2).min(call);
    let start = (call + 2).min(code.len());
    let end = code[start..].iter().position(|i| is_call(&i)).map_or(code.len(), |p| start + p + 2).min(code.len());
    let before = &code[from..start];
    loads.iter().all(|l| wanted(l).is_some_and(|(op, at)| loads_there(&code[start..end], op, at) && !loads_there(before, op, at)))
}

/// `variants(source, name, header, asm)`.
pub fn variants(source: &[char], name: &[char], header: &[char], asm: &str) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body: String = part.clean[part.opening..part.end.min(part.clean.len())].iter().collect();
    if asm.is_empty() || ["volatile", "asm", "goto", "#"].iter().any(|w| body.contains(w)) {
        return vec![];
    }
    let code = instructions(asm);
    let mut out = after_call_children(source, name, &part, header, &|callee, loads| after(&code, callee, loads));
    // the wrapper's sink needs no listing and is `statement_across_call`'s own
    let own = after_call_children(source, name, &part, header, &|_, _| false);
    out.retain(|child| !own.contains(child) && child.1 != source);
    out.truncate(4);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "statement_loads_after_call.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]).iter().collect::<String>()), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(void *p) {\n    s32 a;\n    s32 v;\n    a = M2C_FIELD(p, u16 *, 0x76);\n    v = g(1) - a;\n    h(v);\n}\n";

    fn kids(asm: &str) -> usize {
        variants(&cs(SOURCE), &cs("f"), &[], asm).len()
    }

    #[test]
    fn the_load_moves_only_where_the_target_makes_it_after_the_call() {
        let listing = "glabel f\njal g\n li $a0, 1\nlhu $t6, 0x76($s0)\njal h\n subu $a0, $v0, $t6\n";
        assert_eq!(kids(listing), 1);
        assert_eq!(kids(""), 0);
        assert_eq!(kids("lhu $t6, 0x76($s0)\njal g\n li $a0, 1\njal h\n subu $a0, $v0, $t6\n"), 0);
        assert_eq!(kids("jal g\n lhu $t6, 0x76($s0)\njal h\n subu $a0, $v0, $t6\n"), 0);
        assert_eq!(kids(&listing.replace("lhu", "lh")), 0);
        assert_eq!(kids(&listing.replace("($s0)", "($sp)")), 0);
    }
}
