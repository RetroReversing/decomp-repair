//! prologue_save_fence.py: an empty `do { } while (0);` as the function's first statement, for a target whose prologue
//! saves stay together (the assembly opens with the frame and at least `MIN_SAVES` saves to `$sp`).
use super::cs;
use super::csource::{blank, splitlines, strip};
use super::integer_repair_support::{edit, view};
use super::line_scan::declaration_end;
use super::pattern_repairs::{group, re, slice};

const FAMILY: &str = "prologue_save_fence";
/// `MIN_SAVES`.
pub const MIN_SAVES: usize = 3;
const FENCE: &str = "do { } while (0);";

/// `saves_together(asm)`: whether the assembly opens with the frame, then `MIN_SAVES` or more saves, then something else.
pub fn saves_together(asm: &[char]) -> bool {
    let instruction = re(r"^(?:\s*/\*[^*]*\*/)?\s*([a-z][a-z0-9.]*)\s+([^#\n]*)");
    let directives = ["glabel", "dlabel", "jlabel", "endlabel", "nonmatching"];
    let mut instructions: Vec<(String, Vec<char>)> = vec![];
    for line in splitlines(asm) {
        let Some(hit) = instruction.match_at(line, 0) else { continue };
        let op: String = group(line, &hit, 1).iter().collect();
        if directives.contains(&op.as_str()) {
            continue;
        }
        instructions.push((op, strip(group(line, &hit, 2)).to_vec()));
    }
    if instructions.is_empty() || instructions[0].0 != "addiu" || re(r"\$sp\s*,\s*\$sp\s*,\s*-").match_at(&instructions[0].1, 0).is_none() {
        return false;
    }
    let save = re(r"\$(?:ra|fp|s[0-8]|f\d+)\s*,\s*(?:0[xX][0-9a-fA-F]+|\d+)?\(\$sp\)");
    let saves = |p: &(String, Vec<char>)| ["sw", "sd", "swc1", "sdc1"].contains(&p.0.as_str()) && save.match_at(&p.1, 0).is_some();
    let mut count = 0;
    while count + 1 < instructions.len() && saves(&instructions[count + 1]) {
        count += 1;
    }
    count >= MIN_SAVES
}

/// `variants(source, name, asm='')`: the empty loop after the leading declarations.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    if !saves_together(asm) {
        return vec![];
    }
    let at = declaration_end(&part).unwrap_or(part.opening + 1);
    let blanked = blank(source);
    if re(r"\s*do\s*\{\s*\}\s*while\s*\(\s*0\s*\)\s*;").match_at(slice(&blanked, at, part.end), 0).is_some() {
        return vec![];
    }
    let following = slice(source, at, part.end);
    let indent: Vec<char> = match re(r"\s*?\n([ \t]*)").match_at(following, 0) {
        Some(m) => group(following, &m, 1).to_vec(),
        None => cs("    "),
    };
    let mut text = cs("\n");
    text.extend(indent);
    text.extend(cs(FENCE));
    vec![(cs(FAMILY), edit(source, &[(at, at, text)]))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "prologue_save_fence.saves_together" => Some(b(saves_together(&text(a[0])))),
        "prologue_save_fence.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
