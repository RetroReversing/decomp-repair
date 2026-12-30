//! stray_parameter_seed.py: m2c's parameter that only seeds a local the function sets itself. Complete for every argument.
use super::csource::{find_char, rfind_char, strip};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, span, Edit};
use super::wave3_m_util::{fullmatch, grp};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "stray_parameter_seed",
    families: &["stray_parameter_seed_drop"],
    needs: &["source", "name", "asm"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "stray_parameter_seed_drop";
const WORD: &str = r"(?:s32|u32|int|unsigned int|long)";

fn depth(text: &[char]) -> i64 {
    text.iter().filter(|&&c| c == '{').count() as i64 - text.iter().filter(|&&c| c == '}').count() as i64
}

fn string(t: &[char]) -> String {
    t.iter().collect()
}

/// Whether the listing reads argument register `index` before anything writes it or a call: the parameter is real.
/// An empty listing shows nothing, so it counts as read.
fn argument_read(asm: &[char], index: usize) -> bool {
    let text: String = asm.iter().collect();
    let register = format!("$a{index}");
    let mut instructions = 0;
    let mut calling = false;
    for line in text.lines() {
        let Some((_, code)) = line.rsplit_once("*/") else { continue };
        let code = code.trim();
        let (op, rest) = code.split_once(char::is_whitespace).unwrap_or((code, ""));
        instructions += 1;
        let operands: Vec<&str> = rest.split(',').map(str::trim).collect();
        let uses = |o: &&str| *o == register || o.contains(&format!("({register})"));
        // a store's, a branch's and a move to the coprocessor's first operand is read, another's is written
        let reads_first = op.starts_with('s') && op.ends_with(['b', 'h', 'w', 'd', '1', 'l', 'r']) && operands.len() == 2 && operands[1].contains('(')
            || op.starts_with('b') || matches!(op, "mtc1" | "mult" | "multu" | "div" | "divu" | "jr" | "jalr" | "mthi" | "mtlo");
        let written = !reads_first && operands.first() == Some(&register.as_str());
        if operands.iter().enumerate().any(|(i, o)| (i > 0 || reads_first) && uses(o)) {
            return true;
        }
        // the delay slot of a call still runs before it
        if written || calling {
            return false;
        }
        calling = matches!(op, "jal" | "jalr");
    }
    instructions == 0
}

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__|va_list|__builtin_\w+)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let signature = re(r"\(([^()]*)\)\s*$").search(&clean[..part.opening], 0);
    let Some(signature) = signature else { return vec![] };
    let params_span = span(&signature, 1);
    let params_text = &clean[params_span.0..params_span.1];
    let stripped = strip(params_text);
    if stripped.is_empty() || stripped == cs("void").as_slice() {
        return vec![];
    }
    let mut parameters: Vec<Text> = vec![];
    for piece in params_text.split(|&c| c == ',') {
        let Some(m) = fullmatch(&[&cs(&format!(r"[\w\s*]*?[\s*]({IDENT})\s*"))], 0, piece) else { return vec![] };
        parameters.push(grp(piece, &m, 1).unwrap().to_vec());
    }
    let (base, end) = (part.opening + 1, part.end);
    let body = &clean[base..end.max(base)];
    let seed_re_for = |p: &str| re(&format!(r"(?<![\w.>])(?P<local>{IDENT})\s*=\s*{p}\s*;"));
    let mut seeds: Vec<(Caps, Caps)> = vec![];
    for (index, param) in parameters.iter().enumerate() {
        let p = string(param);
        let uses = finditer(&re(&format!(r"(?<![\w.>]){p}\b")), body, 0, body.len());
        if uses.is_empty() {
            continue;
        }
        if uses.len() != 1 {
            return vec![];
        }
        let Some(seed) = seed_re_for(&p).search(body, 0) else { return vec![] };
        let (ss, se) = span(&seed, 0);
        if depth(&body[..ss]) != 0 {
            return vec![];
        }
        // m2c names a parameter for a register the listing reads; one it does read is no stray
        if argument_read(asm, index) {
            return vec![];
        }
        let local = grp(body, &seed, 1).unwrap().to_vec();
        let l = string(&local);
        let decl_re = re_m(&format!(r"^(?P<lead>[ \t]*)(?P<type>{WORD})[ \t]+{l}[ \t]*;"));
        let Some(declaration) = decl_re.search(body, 0) else { return vec![] };
        if declaration[1].unwrap() > ss || parameters.contains(&local) {
            return vec![];
        }
        if re(&format!(r"(?<![\w.>]){l}\b")).search(&body[declaration[1].unwrap()..ss], 0).is_some()
            || re(&format!(r"(?&)\s*{l}\b")).search(body, 0).is_some()
        {
            return vec![];
        }
        if re(&format!(r"(?<![\w.>]){l}\s*=(?!=)")).search(&body[se..], 0).is_none() {
            return vec![];
        }
        seeds.push((seed, declaration));
    }
    if seeds.is_empty() {
        return vec![];
    }
    let mut out: Vec<(String, Text)> = vec![];
    for kind in [Some("u8"), Some("u16"), None] {
        let mut edits: Vec<Edit> = vec![(params_span.0, params_span.1, cs("void"))];
        for (seed, declaration) in &seeds {
            let (mut a, mut b) = (base + span(seed, 0).0, base + span(seed, 0).1);
            let line = rfind_char(clean, '\n', a) + 1;
            let stop = find_char(clean, '\n', b);
            if stop >= 0 {
                let mut both = clean[line as usize..a].to_vec();
                both.extend_from_slice(&clean[b..stop as usize]);
                if strip(&both).is_empty() {
                    a = line as usize;
                    b = stop as usize + 1;
                }
            }
            edits.push((a, b, vec![]));
            if let Some(k) = kind {
                let ty = span(declaration, 2);
                edits.push((base + ty.0, base + ty.1, cs(k)));
            }
        }
        let item = (FAMILY.to_string(), edit(source, &edits));
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stray_parameter_seed.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &if a.len() > 2 { text(a[2]) } else { vec![] }), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_parameter_the_listing_reads_stays() {
        let source = cs("void f(s32 arg0) {\n    s32 v;\n    v = arg0;\n    v = 1;\n    g(v);\n}\n");
        let offered = |asm: &str| !variants(&source, &cs("f"), &cs(asm)).is_empty();
        assert!(!offered(""));
        assert!(!offered("/* 0 0 0 */ addu $t9, $a0, $zero\n"));
        assert!(!offered("/* 0 0 0 */ sw $a0, 0x68($sp)\n"));
        assert!(!offered("/* 0 0 0 */ jal g\n/* 0 0 0 */ addu $s0, $a0, $zero\n"));
        assert!(offered("/* 0 0 0 */ addiu $a0, $zero, 1\n/* 0 0 0 */ addu $s0, $a0, $zero\n"));
        assert!(offered("/* 0 0 0 */ jal g\n/* 0 0 0 */ nop\n/* 0 0 0 */ addu $s0, $a0, $zero\n"));
    }
}
