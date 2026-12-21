//! Rust-only repair: MIPS O32 calls whose first argument is `f32` (`$fa0`/`$f12`) never write `$a0`, so m2c often
//! hallucinates the caller's live `arg0` as the callee's leading integer/pointer parameter (e.g.
//! `callee(arg0, 0.0f, 0.0f, 255.0f)` with prototype `s32 callee(void *arg0, f32 a1, f32 a2, f32 a3);`).
//!
//! When a `jal <callee>` site in target asm writes `$fa0`/`$f12` with a known float constant (such as
//! `mtc1 $zero, $fa0` -> `0.0f`, or `lui $r, 0xHHHH; [ori $r, $r, 0xLLLL;] mtc1 $r, $fa0`) without writing `$a0`
//! in that block, and the candidate passes a caller parameter (e.g. `arg0`) as argument 0 to a non-float parameter 0
//! (or an unprototyped declaration), replace argument 0 with that float literal and retype parameter 0 to `f32`.
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "o32_float_leading_arg",
    families: &["o32_float_leading_arg"],
    needs: &["source", "name", "asm"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "o32_float_leading_arg";
const LIMIT: usize = 8;

const ENDS_BLOCK: [&str; 19] = [
    "j", "jr", "jal", "jalr", "b", "beq", "bne", "beqz", "bnez", "blez", "bgtz", "bltz", "bgez",
    "bc1t", "bc1f", "beql", "bnel", "beqzl", "bnezl",
];

const STORES: [&str; 9] = ["sw", "sb", "sh", "sd", "swc1", "sdc1", "swl", "swr", "sc"];

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn parse_hex_u32(s: &str) -> Option<u32> {
    let s = s.trim().trim_start_matches('(').trim_end_matches(')').trim();
    let shifted = s.contains(">>");
    let hex_part = s.split(|c: char| !c.is_ascii_hexdigit() && c != 'x' && c != 'X').find(|p| p.starts_with("0x") || p.starts_with("0X"))?;
    let val = u32::from_str_radix(&hex_part[2..], 16).ok()?;
    if shifted || val > 0xFFFF {
        Some(val >> 16)
    } else {
        Some(val)
    }
}

fn format_f32_literal(bits: u32) -> Option<String> {
    if bits == 0 {
        return Some("0.0f".to_string());
    }
    if bits == 0x8000_0000 {
        return Some("-0.0f".to_string());
    }
    let f = f32::from_bits(bits);
    if !f.is_finite() {
        return None;
    }
    // Check clean integer-valued floats like 1.0f, 255.0f, -1.0f.
    if f.fract() == 0.0 && f.abs() < 1e7 {
        let s = format!("{:.1}f", f);
        if s.trim_end_matches('f').parse::<f32>().ok().map(f32::to_bits) == Some(bits) {
            return Some(s);
        }
    }
    let s = format!("{f}f");
    let s = if s.contains('.') || s.contains('e') || s.contains('E') {
        s
    } else {
        format!("{f}.0f")
    };
    if s.trim_end_matches('f').parse::<f32>().ok().map(f32::to_bits) == Some(bits) {
        Some(s)
    } else {
        None
    }
}

#[derive(Default)]
struct BlockState {
    a0_written: bool,
    fa0_bits: Option<u32>,
    gpr_bits: BTreeMap<String, u32>,
}

impl BlockState {
    fn clear(&mut self) {
        self.a0_written = false;
        self.fa0_bits = None;
        self.gpr_bits.clear();
    }

    fn step(&mut self, op: &str, args: &str) {
        let parts: Vec<&str> = args.split(',').map(str::trim).collect();
        if op == "mtc1" && parts.len() == 2 {
            let src = parts[0];
            let dst = parts[1];
            if dst == "$fa0" || dst == "$f12" {
                if src == "$zero" || src == "$0" {
                    self.fa0_bits = Some(0);
                } else if let Some(&bits) = self.gpr_bits.get(src) {
                    self.fa0_bits = Some(bits);
                } else {
                    self.fa0_bits = None;
                }
            }
            return;
        }
        if op == "lui" && parts.len() == 2 {
            let dst = parts[0];
            if dst == "$a0" {
                self.a0_written = true;
            }
            if let Some(hi) = parse_hex_u32(parts[1]) {
                self.gpr_bits.insert(dst.to_string(), hi << 16);
            } else {
                self.gpr_bits.remove(dst);
            }
            return;
        }
        if op == "ori" && parts.len() == 3 {
            let dst = parts[0];
            if dst == "$a0" {
                self.a0_written = true;
            }
            if dst == parts[1] {
                if let Some(&hi) = self.gpr_bits.get(dst) {
                    let lo_str = parts[2].trim().trim_start_matches('(').trim_end_matches(')').trim();
                    let lo_hex = lo_str
                        .split(|c: char| !c.is_ascii_hexdigit() && c != 'x' && c != 'X')
                        .find(|p| p.starts_with("0x") || p.starts_with("0X"));
                    if let Some(h) = lo_hex {
                        if let Ok(lo) = u32::from_str_radix(&h[2..], 16) {
                            self.gpr_bits.insert(dst.to_string(), hi | (lo & 0xFFFF));
                            return;
                        }
                    }
                }
            }
            self.gpr_bits.remove(dst);
            return;
        }
        if !STORES.contains(&op) {
            if let Some(&dst) = parts.first() {
                if dst == "$a0" {
                    self.a0_written = true;
                }
                if dst == "$fa0" || dst == "$f12" {
                    self.fa0_bits = None;
                }
                self.gpr_bits.remove(dst);
            }
        }
    }
}

/// For each `jal <callee>` where `$a0` was NOT written in the block and `$fa0`/`$f12` WAS loaded
/// with a known float constant, record `callee -> float_literal`.
fn o32_float_leading_callees(asm: &[char]) -> BTreeMap<String, String> {
    let text: String = asm.iter().collect();
    let mut code: Vec<(String, String)> = vec![];
    for raw_line in text.lines() {
        let mut line = raw_line.trim();
        if let Some(end_comment) = line.find("*/") {
            if line.starts_with("/*") {
                line = line[end_comment + 2..].trim();
            }
        }
        if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
            continue;
        }
        if line.ends_with(':') {
            code.push(("label".to_string(), String::new()));
            continue;
        }
        let mut split = line.splitn(2, char::is_whitespace);
        let op = split.next().unwrap_or("").trim();
        let args = split.next().unwrap_or("").trim();
        if op == "glabel" || op == "endlabel" || op == "nonmatching" || op.starts_with('.') {
            continue;
        }
        code.push((op.to_string(), args.to_string()));
    }

    let mut out: BTreeMap<String, String> = BTreeMap::new();
    let mut st = BlockState::default();
    let mut i = 0;
    while i < code.len() {
        let (ref op, ref args) = code[i];
        if op == "label" {
            st.clear();
        } else if op == "jal" || op == "jalr" {
            if i + 1 < code.len() {
                let (ref o2, ref a2) = code[i + 1];
                if o2 != "label" {
                    st.step(o2, a2);
                }
            }
            if op == "jal" && !st.a0_written {
                if let Some(bits) = st.fa0_bits {
                    if let Some(lit) = format_f32_literal(bits) {
                        let callee = args.split_whitespace().next().unwrap_or("").to_string();
                        if !callee.is_empty() {
                            out.entry(callee).or_insert(lit);
                        }
                    }
                }
            }
            st.clear();
            i += 2;
            continue;
        } else if ENDS_BLOCK.contains(&op.as_str()) {
            st.clear();
        } else {
            st.step(op, args);
        }
        i += 1;
    }
    out
}

fn arguments(t: &[char], open: usize) -> Option<(Vec<(usize, usize)>, usize)> {
    let mut depth = 0i32;
    let mut start = open + 1;
    let mut out = vec![];
    for (i, &c) in t.iter().enumerate().skip(open) {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    let tail: String = t[start..i].iter().collect();
                    if !tail.trim().is_empty() || !out.is_empty() {
                        out.push((start, i));
                    }
                    return Some((out, i));
                }
            }
            ',' if depth == 1 => {
                out.push((start, i));
                start = i + 1;
            }
            ';' => return None,
            _ => {}
        }
    }
    None
}

fn declaration(t: &[char], callee: &str, limit: usize) -> Option<(usize, usize)> {
    let name: Vec<char> = callee.chars().collect();
    let mut i = 0;
    let mut found = None;
    while i + name.len() <= limit {
        if t[i..i + name.len()] == name[..]
            && (i == 0 || !is_ident(t[i - 1]))
            && t.get(i + name.len()).is_some_and(|c| !is_ident(*c))
        {
            let mut j = i + name.len();
            while j < limit && t[j].is_whitespace() {
                j += 1;
            }
            if j < limit && t[j] == '(' {
                if let Some((_args, close_idx)) = arguments(t, j) {
                    if close_idx < limit {
                        let mut m = close_idx + 1;
                        while m < limit && t[m].is_whitespace() {
                            m += 1;
                        }
                        if m < limit && t[m] == ';' {
                            found = Some((j + 1, close_idx));
                        }
                    }
                }
            }
        }
        i += 1;
    }
    found
}

fn is_float_param(param: &str) -> bool {
    let words: Vec<&str> = param
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|w| !w.is_empty())
        .collect();
    words.iter().any(|w| matches!(*w, "f32" | "float" | "f64" | "double"))
}

fn is_float_arg_expr(expr: &str) -> bool {
    let e = expr.trim();
    if e.ends_with('f') || e.ends_with('F') {
        let body = &e[..e.len() - 1];
        if body.contains('.') || body.parse::<f32>().is_ok() {
            return true;
        }
    }
    e.starts_with("(f32)") || e.starts_with("(float)")
}

fn caller_param_names(clean: &[char], opening: usize) -> Vec<String> {
    let sig = &clean[..opening];
    let Some(rp) = sig.iter().rposition(|&c| c == ')') else {
        return vec![];
    };
    let mut depth = 0i32;
    let mut lp = None;
    for i in (0..=rp).rev() {
        match sig[i] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    lp = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(lp) = lp else { return vec![] };
    let Some((spans, _)) = arguments(sig, lp) else {
        return vec![];
    };
    let mut names = vec![];
    for (a, b) in spans {
        let p: String = sig[a..b].iter().collect();
        let trimmed = p.trim();
        if trimmed == "void" || trimmed.is_empty() {
            continue;
        }
        if let Some(last) = trimmed
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .filter(|w| !w.is_empty())
            .last()
        {
            names.push(last.to_string());
        }
    }
    names
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    if asm.is_empty() {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let targets = o32_float_leading_callees(asm);
    if targets.is_empty() {
        return vec![];
    }
    let caller_params = caller_param_names(clean, part.opening);
    if caller_params.is_empty() {
        return vec![];
    }

    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut seen: Vec<Vec<char>> = vec![];

    for (callee, float_lit) in &targets {
        let callee_chars: Vec<char> = callee.chars().collect();
        let mut call_sites: Vec<(usize, Vec<(usize, usize)>)> = vec![];
        let mut i = part.opening + 1;
        while i + callee_chars.len() < part.end {
            if clean[i..i + callee_chars.len()] == callee_chars[..]
                && (i == 0 || !is_ident(clean[i - 1]))
                && clean[i - 1] != '.'
                && clean[i - 1] != '>'
                && clean.get(i + callee_chars.len()).is_some_and(|c| !is_ident(*c))
            {
                let mut j = i + callee_chars.len();
                while j < part.end && clean[j].is_whitespace() {
                    j += 1;
                }
                if j < part.end && clean[j] == '(' {
                    if let Some((args, _)) = arguments(clean, j) {
                        if !args.is_empty() {
                            call_sites.push((j, args));
                        }
                    }
                }
            }
            i += 1;
        }
        if call_sites.is_empty() {
            continue;
        }

        // Check that at least one call site passes a caller parameter (e.g. `arg0`) as arg 0.
        let mut arg0_edits: Vec<(usize, usize, Vec<char>)> = vec![];
        let mut max_arity = 0usize;
        let mut sample_args: Vec<String> = vec![];
        for (_, args) in &call_sites {
            let a0: String = source[args[0].0..args[0].1].iter().collect();
            let a0_trim = a0.trim();
            if caller_params.iter().any(|p| p == a0_trim) {
                let lead_ws: String = a0.chars().take_while(|c| c.is_whitespace()).collect();
                arg0_edits.push((args[0].0, args[0].1, cs(&format!("{lead_ws}{float_lit}"))));
                if args.len() > max_arity {
                    max_arity = args.len();
                    sample_args = args.iter().map(|&(a, b)| source[a..b].iter().collect::<String>()).collect();
                }
            }
        }
        if arg0_edits.is_empty() {
            continue;
        }

        let mut edits = arg0_edits;
        if let Some((ps, pe)) = declaration(clean, callee, part.opening) {
            let param_text: String = source[ps..pe].iter().collect();
            if param_text.trim().is_empty() {
                // Unprototyped `callee();` -> synthesize `(f32, ...)`
                let mut synthesized = vec!["f32".to_string()];
                for arg_expr in sample_args.iter().skip(1) {
                    synthesized.push(if is_float_arg_expr(arg_expr) {
                        "f32".to_string()
                    } else {
                        "s32".to_string()
                    });
                }
                edits.push((ps, pe, cs(&synthesized.join(", "))));
            } else if let Some((p_spans, _)) = arguments(clean, ps - 1) {
                if !p_spans.is_empty() {
                    let p0: String = source[p_spans[0].0..p_spans[0].1].iter().collect();
                    if !is_float_param(&p0) {
                        let lead_ws: String = p0.chars().take_while(|c| c.is_whitespace()).collect();
                        edits.push((p_spans[0].0, p_spans[0].1, cs(&format!("{lead_ws}f32"))));
                    }
                }
            }
        }

        let cand = edit(source, &edits);
        if cand != source && !seen.contains(&cand) {
            seen.push(cand.clone());
            out.push((cs(FAMILY), cand));
            if out.len() >= LIMIT {
                break;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "o32_float_leading_arg.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "\
glabel func_802CD738
    addiu      $sp, $sp, -0x18
    sw         $ra, 0x14($sp)
    sw         $a0, 0x18($sp)
    lbu        $v0, 0x18($a0)
    addiu      $at, $zero, 0x8
    beql       $v0, $zero, .L802CD794
     lw        $ra, 0x14($sp)
    beql       $v0, $at, .L802CD794
     lw        $ra, 0x14($sp)
    mtc1       $zero, $fa0
    lui        $a3, (0x437F0000 >> 16)
    mfc1       $a2, $fa0
    jal        func_80221F44
     mov.s     $fa1, $fa0
    or         $a0, $zero, $zero
    or         $a1, $zero, $zero
    addiu      $a2, $zero, 0x140
    jal        func_8021FB54
     addiu     $a3, $zero, 0xF0
";

    fn run(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("func_802CD738"), &cs(asm))
            .into_iter()
            .map(|(_, t)| t.iter().collect())
            .collect()
    }

    #[test]
    fn replaces_stray_arg0_with_o32_float_zero_and_retypes_proto() {
        let src = "\
s32 drawFillRect();
s32 func_80221F44(void *arg0, f32 a1, f32 a2, f32 a3);
s32 func_8023413C();
void func_802CD738(void *arg0, s32 arg1)
{
  u8 temp_v0;
  temp_v0 = *((u8 *) (((char *) arg0) + 0x18));
  if (((temp_v0 & 0xFF) != 0) && (temp_v0 != 8))
  {
    func_80221F44(arg0, 0.0f, 0.0f, 255.0f);
    drawFillRect(0, 0, 0x140, 0xF0);
    func_8023413C(*((s32 *) (((char *) arg0) + 0x14)));
  }
}
";
        let out = run(src, ASM);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("s32 func_80221F44(f32, f32 a1, f32 a2, f32 a3);"), "{}", out[0]);
        assert!(out[0].contains("func_80221F44(0.0f, 0.0f, 0.0f, 255.0f);"), "{}", out[0]);
    }

    #[test]
    fn synthesizes_prototype_for_unprototyped_callee() {
        let src = "\
s32 func_80221F44();
void func_802CD738(void *arg0)
{
  func_80221F44(arg0, 0.0f, 0.0f, 255.0f);
}
";
        let out = run(src, ASM);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("s32 func_80221F44(f32, f32, f32, f32);"), "{}", out[0]);
        assert!(out[0].contains("func_80221F44(0.0f, 0.0f, 0.0f, 255.0f);"), "{}", out[0]);
    }

    #[test]
    fn decodes_nonzero_lui_mtc1_float_literal() {
        let asm = "\
glabel func_802CD738
    lui        $t0, 0x3F80
    mtc1       $t0, $f12
    jal        func_80221F44
     nop
";
        let src = "\
void func_80221F44(void *p, f32 b);
void func_802CD738(void *arg0)
{
  func_80221F44(arg0, 2.0f);
}
";
        let out = run(src, asm);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("void func_80221F44(f32, f32 b);"), "{}", out[0]);
        assert!(out[0].contains("func_80221F44(1.0f, 2.0f);"), "{}", out[0]);
    }

    #[test]
    fn skips_when_a0_is_explicitly_written_before_call() {
        let asm = "\
glabel func_802CD738
    mtc1       $zero, $fa0
    move       $a0, $s0
    jal        func_80221F44
     nop
";
        let src = "\
void func_80221F44(void *p, f32 b);
void func_802CD738(void *arg0)
{
  func_80221F44(arg0, 2.0f);
}
";
        assert!(run(src, asm).is_empty());
    }
}
