//! Rust-only repair: a counter started in a `for` header lifted into a one-shot scope at the head of the run.
//!
//! The target sets the counter right after the call, before the other loads; `for (i = 0;` starts it last.
//! loop_weight_scope lifts only a start written as its own statement. KMC GCC 2.7.2, an N64 function: 60 -> 0.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "for_header_counter_scope",
    families: &["for_header_counter_scope"],
    needs: &["source", "name"],
    order: 184,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "for_header_counter_scope";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let mut out: Vec<(Text, Text)> = vec![];
    for m in re_m(r"^([ \t]*)for \(([A-Za-z_]\w*) = (-?\d+);").find_all(body).iter().take(6) {
        let group = |k: usize| body[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].iter().collect::<String>();
        let (indent, counter, start) = (group(1), group(2), group(3));
        let at = m[0].unwrap();
        // the straight run above: statements at the loop's own indent
        let mut head = at;
        let mut after_call = None;
        while head > 1 {
            let line_start = body[..head - 1].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let line: String = body[line_start..head - 1].iter().collect();
            let line = line.strip_prefix(&indent).unwrap_or("");
            if line.is_empty() || line.starts_with([' ', '\t', '}']) || line.contains('{') || !line.ends_with(';') {
                break;
            }
            if after_call.is_none() && !re(r"[A-Za-z_]\w*\(").find_all(&cs(line)).is_empty() {
                after_call = Some(head);
            }
            head = line_start;
        }
        let mut spots = vec![head];
        spots.extend(after_call);
        spots.retain(|&s| s < at);
        for spot in spots {
            let mut child = source.to_vec();
            let header = part.opening + at + indent.chars().count() + "for (".len();
            child.splice(header..header + format!("{counter} = {start}").chars().count(), std::iter::empty());
            let scope = format!("{indent}do {{ {counter} = {start}; }} while (0);\n");
            child.splice(part.opening + spot..part.opening + spot, scope.chars());
            out.push((cs(FAMILY), child));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "for_header_counter_scope.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_start_goes_after_the_call() {
        let out = variants(&cs("void f(void) {\n    s32 i;\n\n    g();\n    a = 1;\n    for (i = 0; i < 3; i++) {\n    }\n}\n"), &cs("f"));
        assert!(out.iter().any(|(_, t)| t.iter().collect::<String>().contains("g();\n    do { i = 0; } while (0);\n    a = 1;\n    for (; i < 3; i++)")), "{}", out.len());
    }
}
