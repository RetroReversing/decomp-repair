//! stack_byte_loop_base.py: retain a stack-byte buffer base through a guarded in-place copy loop.
use super::csource::splitlines;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, rstrip, slice, slice_from, span};
use super::{cs, rx};
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "stack_byte_loop_base";
const BYTE: &str = r"(?:u8|unsigned\s+char)";
const REG: &str = r"\$\w+";
const ZERO: &str = r"(?:0x0|0)?";
const OFFSET: &str = r"(?:0x[0-9a-fA-F]+|[0-9]+)";

fn target_pattern() -> String {
    format!(
        r"(?m)^addiu (?P<base>{REG}), \$sp, (?P<offset>{OFFSET})\nbeqz (?P<head>{REG}), \.L\w+\nsb (?P=head), (?P=offset)\(\$sp\)\n[^\n]+\n(?P<loop>\.L\w+):\naddu (?P<old>{REG}), (?P=base), (?P<idx>{REG})\nlbu (?P<byte>{REG}), {ZERO}\((?P=old)\)\naddiu (?P<input>{REG}), (?P=input), (?:1|0x1)\naddiu (?P=idx), (?P=idx), (?:1|0x1)\naddiu (?P=byte), (?P=byte), -(?:1|0x1)\nsb (?P=byte), {ZERO}\((?P=old)\)\nlbu (?P<next>{REG}), {ZERO}\((?P=input)\)\n(?:move|addu|or) (?P<dst>{REG}), (?P=base)(?:, \$zero)?\naddu (?P=dst), (?P=dst), (?P=idx)\nbnez (?P=next), (?P=loop)\nsb (?P=next), {ZERO}\((?P=dst)\)$"
    )
}

fn source_pattern() -> String {
    r"(?P<array>@I)\s*\[\s*0\s*\]\s*=\s*(?P<head>@I)\s*;\s*if\s*\(\s*(?P=head)\s*!=\s*0\s*\)\s*{\s*(?P<input>@I)\s*=\s*@I\s*;\s*do\s*{\s*(?P<address>@I)\s*=\s*(?P<old>(?&)\s*(?:\(\s*(?P=array)\s*\)|(?P=array))\s*\[\s*(?P<index>@I)\s*\])\s*;\s*(?P<value>@I)\s*=\s*\*\s*(?P=address)\s*;\s*(?P=input)\s*\+=\s*1\s*;\s*(?P=index)\s*\+=\s*1\s*;\s*\*\s*(?P=address)\s*=\s*(?P=value)\s*-\s*1\s*;\s*(?P<next>@I)\s*=\s*\*\s*(?P=input)\s*;\s*(?P<new>(?:\(\s*(?P=array)\s*\)|(?P=array))\s*\[\s*(?P=index)\s*\])\s*=\s*(?P=next)\s*;\s*}\s*while\s*\(\s*(?P=next)\s*!=\s*0\s*\)\s*;\s*}"
        .replace("@I", IDENT)
}

/// `variants(source, name, arch, asm, header='')`.
pub fn variants(source: &[char], name: &[char], arch: Option<&[char]>, asm: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if arch != Some(&cs("mips")[..]) {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    if !asm.contains(&'$') || !super::pattern_repairs::contains(asm, "$sp") {
        return vec![];
    }
    let stripped = super::csource::sub(&re(r"/\*[^\n]*?\*/"), asm, &[]);
    let mut lines: Text = vec![];
    for (i, line) in splitlines(&stripped).iter().enumerate() {
        if i > 0 {
            lines.push('\n');
        }
        let mut first = true;
        for word in line.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
            if !first {
                lines.push(' ');
            }
            first = false;
            lines.extend_from_slice(word);
        }
    }
    if rx(&[&cs(&target_pattern())], 0).search(&lines, 0).is_none() {
        return vec![];
    }
    let source_re = rx(&[&cs(&source_pattern())], 0);
    let g = |n: &str| source_re.names[n];
    for lp in finditer(&source_re, &part.clean, part.opening + 1, part.end) {
        let array = group(&part.clean, &lp, g("array")).to_vec();
        let start = lp[0].unwrap();
        if !matches!(rstrip(slice(&part.clean, part.opening, start)).last(), Some(';' | '{' | '}' | ':')) {
            continue;
        }
        let body = part.body();
        let Some(decls) = re(r"(?:\s*[^;{}=]+;)+").match_at(body, 0) else { continue };
        let declarations = &body[..decls[1].unwrap()];
        let local_array = re(&format!(r"\b({BYTE})\s+{}\s*\[\s*[1-9][0-9]*\s*\]\s*;", array.iter().collect::<String>()));
        let Some(decl) = local_array.search(declarations, 0) else { continue };
        let ty = group(declarations, &decl, 1).to_vec();
        let mut pointer = cs("__repair_byte_buffer");
        let mut hay = part.clean.clone();
        hay.push('\n');
        hay.extend_from_slice(header);
        let tokens: Vec<Text> = finditer(&re(IDENT), &hay, 0, hay.len()).iter().map(|m| slice(&hay, m[0].unwrap(), m[1].unwrap()).to_vec()).collect();
        while tokens.contains(&pointer) {
            pointer.push('_');
        }
        let line_start = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent: Text = slice_from(source, line_start).iter().take_while(|&&c| c != '\n' && py_isspace(c)).copied().collect();
        let index = group(&part.clean, &lp, g("index")).to_vec();
        let j = |parts: &[&[char]]| -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() };
        let nl = cs("\n    ");
        let (os, oe) = span(&lp, g("old"));
        let (ns, ne) = span(&lp, g("new"));
        let text = edit(
            source,
            &[
                (part.opening + 1, part.opening + 1, j(&[&nl, &ty, &cs(" *"), &pointer, &cs(";")])),
                (start, start, j(&[&pointer, &cs(" = "), &array, &cs(";\n"), &indent])),
                (os, oe, j(&[&pointer, &cs(" + "), &index])),
                (ns, ne, j(&[&pointer, &cs("["), &index, &cs("]")])),
            ],
        );
        return vec![(cs(FAMILY), text)];
    }
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "stack_byte_loop_base.variants" => {
            let arch = if a[2] == "none" { None } else { Some(text(a[2])) };
            let header = if a.len() > 4 { text(a[4]) } else { vec![] };
            Some(list(&variants(&text(a[0]), &text(a[1]), arch.as_deref(), &text(a[3]), &header), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
