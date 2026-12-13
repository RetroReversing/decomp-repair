//! Rust-only repair: a store to a global that the target makes through the base address it also passes to a call.
//!
//! The target sets `$a0` to `&D_base` for a call and, in the call's delay slot, stores through that same register:
//! `addiu $a0,$a0,%lo(D_8008B3A4); jal f; sw $v0,0x18($a0)`. A draft spells the store as its own global,
//! `D_8008B3BC = 1;`, which the compiler writes as `lui $at / sw %lo(D_8008B3BC)($at)`. Writing both through one
//! pointer local, `p = (char *)&D_8008B3A4; *(s32 *)(p + 0x18) = 1; f(p);`, lets the compiler keep the address in
//! `$a0` for both (SN 2.8.1 then reproduces the delay-slot store; measured on two N64 functions of one game).
//!
//! #2950 retired rebasing a global on a separately declared neighbour from symbol proximity alone. This family
//! does not guess from proximity: it fires only when the target's own code stores at `off($r)` with `$r` built
//! from `%lo(D_base)`, at exactly the stored global's address and width, and the target never names the stored
//! global itself. The rewrite then spells the access the target makes.
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};
use std::collections::HashMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "call_base_field_store",
    families: &["call_base_field_store"],
    needs: &["source", "name", "header", "asm"],
    order: 88,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "call_base_field_store";
/// How many statements away from the store the call that passes the base may be.
const WINDOW: usize = 3;

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn address(sym: &str) -> Option<u32> {
    let hex = sym.strip_prefix("D_")?;
    (hex.len() == 8).then(|| u32::from_str_radix(hex, 16).ok()).flatten()
}

fn number(t: &str) -> Option<i64> {
    let (neg, t) = t.strip_prefix('-').map_or((false, t), |r| (true, r));
    let v = match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok()?,
        None => t.parse().ok()?,
    };
    Some(if neg { -v } else { v })
}

/// `(base symbol, offset, width)` for each store the target makes through a register built from `%lo(base)`.
fn evidence(asm: &str) -> Vec<(String, i64, usize)> {
    let mut held: HashMap<String, String> = HashMap::new();
    let mut found = vec![];
    let mut clear_after: Option<usize> = None;
    for line in asm.lines() {
        let body = line.rsplit("*/").next().unwrap_or(line).trim();
        let mut parts = body.splitn(2, char::is_whitespace);
        let op = parts.next().unwrap_or("");
        if op.is_empty() || op.ends_with(':') || op == "glabel" || op == "endlabel" || op.starts_with('.') {
            continue;
        }
        let args: Vec<String> = parts.next().unwrap_or("").split(',').map(|a| a.trim().to_string()).collect();
        let width = match op {
            "sb" => Some(1),
            "sh" => Some(2),
            "sw" => Some(4),
            _ => None,
        };
        if let (Some(w), Some(mem)) = (width, args.get(1)) {
            if let Some((off, reg)) = mem.trim_end_matches(')').split_once('(') {
                if let (Some(sym), Some(off)) = (held.get(reg), number(off.trim())) {
                    if off > 0 && off < 0x8000 {
                        found.push((sym.clone(), off, w));
                    }
                }
            }
        } else if op == "addiu" && args.len() == 3 && args[2].starts_with("%lo(") {
            let sym = args[2].trim_start_matches("%lo(").trim_end_matches(')').to_string();
            held.insert(args[0].clone(), sym);
        } else if !op.starts_with('b') && !op.starts_with('j') && !op.starts_with('s') {
            if let Some(dst) = args.first() {
                held.remove(dst);
            }
        }
        if let Some(n) = clear_after.as_mut() {
            if *n == 0 {
                held.clear();
                clear_after = None;
            } else {
                *n -= 1;
            }
        }
        if op == "jal" || op == "jalr" {
            clear_after = Some(0);
        }
    }
    found
}

fn width_of(ty: &str) -> Option<usize> {
    let t = ty.replace("volatile", "").replace("unsigned", "").replace("signed", "");
    match t.split_whitespace().last()? {
        "s8" | "u8" | "char" => Some(1),
        "s16" | "u16" | "short" => Some(2),
        "s32" | "u32" | "int" | "long" | "f32" | "float" => Some(4),
        _ => None,
    }
}

/// The declared scalar type of `sym`, and whether `sym` is declared an array.
fn declared(context: &[char], sym: &str) -> (Option<String>, bool) {
    let decl = re(&format!(r"(?:^|[;}}\n])\s*extern\s+([A-Za-z_][\w\s]*?)\s+{sym}\s*(\[[^\]]*\])?\s*;"));
    match finditer(&decl, context, 0, context.len()).first() {
        Some(m) => (Some(st(group(context, m, 1)).split_whitespace().collect::<Vec<_>>().join(" ")), m[4].is_some()),
        None => (None, false),
    }
}

/// Statement spans `(start, end_after_semicolon)` directly inside `[from, to)`, with their nesting depth.
fn statements(clean: &[char], from: usize, to: usize) -> Vec<(usize, usize, usize)> {
    let mut out = vec![];
    let (mut depth, mut start, mut paren) = (0usize, from, 0i32);
    for i in from..to {
        match clean[i] {
            '(' => paren += 1,
            ')' => paren -= 1,
            '{' if paren == 0 => {
                depth += 1;
                start = i + 1;
            }
            '}' if paren == 0 => {
                depth = depth.saturating_sub(1);
                start = i + 1;
            }
            ';' if paren == 0 => {
                let s = start + clean[start..i].iter().take_while(|c| c.is_whitespace()).count();
                out.push((s, i + 1, depth));
                start = i + 1;
            }
            _ => {}
        }
    }
    out
}

fn word(sym: &str) -> String {
    format!(r"(?<![\w.>])&?\s*{sym}\b(?!\s*\[)")
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let asm = st(asm);
    let proofs = evidence(&asm);
    if proofs.is_empty() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(source);
    let stmts = statements(clean, part.opening + 1, part.end.saturating_sub(1));
    let store = re(&format!(r"^(D_[0-9A-Fa-f]{{8}})\s*=(?!=)\s*([^;]*);$"));
    let mut out: Vec<(Text, Text)> = vec![];
    for (k, &(s, e, depth)) in stmts.iter().enumerate() {
        let Some(m) = store.match_at(&clean[s..e], 0) else { continue };
        let target = st(group(&clean[s..e], &m, 1));
        let value = st(group(&source[s..e], &m, 2)).trim().to_string();
        let Some(at) = address(&target) else { continue };
        if asm.contains(&target) {
            continue;
        }
        let (ty, _) = declared(&context, &target);
        for (base, off, w) in &proofs {
            if address(base).map(|b| b as i64 + off) != Some(at as i64) {
                continue;
            }
            if ty.as_deref().and_then(width_of).is_some_and(|tw| tw != *w) {
                continue;
            }
            let ty = ty.clone().unwrap_or_else(|| match w {
                1 => "s8".into(),
                2 => "s16".into(),
                _ => "s32".into(),
            });
            let uses = re(&word(base));
            let lo = k.saturating_sub(WINDOW);
            let hi = (k + WINDOW).min(stmts.len() - 1);
            for j in lo..=hi {
                let (cs_, ce, cd) = stmts[j];
                if j == k || cd != depth {
                    continue;
                }
                // Only plain statement boundaries between them: the store must not leave its block or an arm.
                let (a, b) = if j < k { (ce, s) } else { (e, cs_) };
                if clean[a..b].iter().any(|&c| c == '{' || c == '}') {
                    continue;
                }
                let call = &clean[cs_..ce];
                if !call.contains(&'(') || uses.search(call, 0).is_none() {
                    continue;
                }
                let call_text = st(call);
                if call_text.trim_start().starts_with("return") || call_text.contains(&format!("{base} =")) {
                    continue;
                }
                if j < k {
                    // The value may not depend on what the call assigned.
                    let assigned = re(&format!(r"^({IDENT})\s*=(?!=)"));
                    if let Some(a) = assigned.match_at(call, 0) {
                        let var = st(group(call, &a, 1));
                        if re(&format!(r"\b{var}\b")).search(&cs(&value), 0).is_some() {
                            continue;
                        }
                    }
                }
                let local = if re(r"\bbase\b").search(clean, 0).is_some() { "base_ptr" } else { "base" };
                let rewritten = st(&super::csource::sub_with(&uses, &source[cs_..ce], |_, _| cs(local)));
                let block = format!(
                    "{{ char *{local} = (char *)&{base}; *({ty} *)({local} + 0x{off:X}) = {value}; {rewritten} }}"
                );
                let mut text = source.to_vec();
                // Later span first, so the earlier offsets stay valid.
                let mut edits = [(s, e, String::new()), (cs_, ce, block)];
                edits.sort_by(|x, y| y.0.cmp(&x.0));
                for (a, b, r) in edits {
                    text.splice(a..b, r.chars());
                }
                if text != source && !out.iter().any(|(_, t)| *t == text) {
                    out.push((cs(FAMILY), text));
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_base_field_store.variants" => {
            let header = a.get(2).map_or(vec![], |h| if *h == "none" { vec![] } else { text(h) });
            let asm = a.get(3).map_or(vec![], |h| text(h));
            let v = variants(&text(a[0]), &text(a[1]), &header, &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "glabel f
/* 0 */  jal        g0
/* 4 */  nop
/* 8 */  lui        $a0, %hi(D_8008B3A4)
/* C */  addiu      $a0, $a0, %lo(D_8008B3A4)
/* 10 */  addiu      $v0, $zero, 0x1
/* 14 */  jal        g1
/* 18 */  sw         $v0, 0x18($a0)
/* 1C */  jr         $ra
/* 20 */  nop
";

    fn run(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(""), &cs(asm)).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn store_through_the_base_the_call_receives() {
        let src = "extern int D_8008B3BC;\nextern char D_8008B3A4[];\ns32 f(void) {\n    g0();\n    g1(D_8008B3A4);\n    D_8008B3BC = 1;\n    return 1;\n}\n";
        let out = run(src, ASM);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("{ char *base = (char *)&D_8008B3A4; *(int *)(base + 0x18) = 1; g1(base); }"), "{}", out[0]);
        assert!(!out[0].contains("D_8008B3BC = 1"));
    }

    #[test]
    fn byte_store_keeps_its_width_and_moves_before_the_call() {
        let asm = ASM.replace("sw         $v0", "sb         $s0").replace("0x18($a0)", "0x30($a0)").replace("B3A4", "9830");
        let src = "extern signed char D_80089860;\nextern char D_80089830[];\ns32 f(s8 a) {\n    g1(D_80089830, 1);\n    D_80089860 = a;\n    return 0;\n}\n";
        let out = run(src, &asm);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("*(signed char *)(base + 0x30) = a; g1(base, 1); }"), "{}", out[0]);
    }

    #[test]
    fn proximity_alone_is_not_evidence() {
        // #2950: the target names the global itself, so nothing shows it is reached through the base.
        let asm = "/* 0 */ lui $at, %hi(D_8008B3BC)\n/* 4 */ jal g1\n/* 8 */ sw $v0, %lo(D_8008B3BC)($at)\n";
        let src = "extern int D_8008B3BC;\nextern char D_8008B3A4[];\ns32 f(void) {\n    g1(D_8008B3A4);\n    D_8008B3BC = 1;\n    return 1;\n}\n";
        assert!(run(src, asm).is_empty());
        // A different offset is not this global either.
        let src = src.replace("D_8008B3BC", "D_8008B3C0");
        assert!(run(&src, ASM).is_empty());
    }

    #[test]
    fn width_mismatch_and_other_blocks_are_left_alone() {
        let src = "extern s16 D_8008B3BC;\nextern char D_8008B3A4[];\ns32 f(void) {\n    g1(D_8008B3A4);\n    D_8008B3BC = 1;\n    return 1;\n}\n";
        assert!(run(src, ASM).is_empty());
        let src = "extern int D_8008B3BC;\nextern char D_8008B3A4[];\ns32 f(s32 x) {\n    if (x) { g1(D_8008B3A4); }\n    D_8008B3BC = 1;\n    return 1;\n}\n";
        assert!(run(src, ASM).is_empty());
    }
}
