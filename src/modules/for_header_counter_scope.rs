//! Rust-only repair: a counter started in a `for` header lifted into a one-shot scope at the head of the run.
//!
//! The target sets the counter right after the call, before the other loads; `for (i = 0;` starts it last.
//! loop_weight_scope lifts only a start written as its own statement. KMC GCC 2.7.2, an N64 function: 60 -> 0.
//!
//! The run ends at a statement that mentions the counter (`if (x) return i;`, `i = 7;`), jumps to code that may read it,
//! or carries a label. The counter must be a plain local: a call or the caller could read a global one.
use super::csource::unbraced_body;
use super::integer_repair_support::view;
use super::loop_tail_step_into_for::plain_local;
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
        if !plain_local(&part, &counter) {
            continue;
        }
        let stops = re(&format!(r"\b(?:{counter}|goto|break|continue)\b|^(?:case\b|[A-Za-z_]\w*\s*:(?!:))"));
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
            if stops.search(&cs(line), 0).is_some() || unbraced_body(&part.clean, part.opening + line_start) {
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

    fn spots(above: &str) -> Vec<String> {
        let src = format!("s32 f(s32 n) {{\n    s32 i;\n    s32 v;\n\n{above}    for (i = 0; i < 3; i++) {{\n    }}\n    return i;\n}}\n");
        variants(&cs(&src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect::<String>().split("\n\n").nth(1).unwrap().split("    for (").next().unwrap().to_string()).collect()
    }

    const START: &str = "    do { i = 0; } while (0);\n";

    #[test]
    fn the_start_stays_below_what_reads_or_sets_the_counter() {
        assert_eq!(spots("    g();\n    if (n) return i;\n    v = 1;\n"), [format!("    g();\n    if (n) return i;\n{START}    v = 1;\n")]);
        assert_eq!(spots("    g();\n    i = 7;\n    v = 1;\n"), [format!("    g();\n    i = 7;\n{START}    v = 1;\n")]);
        assert_eq!(spots("    g();\n    if (n) goto out;\n    v = 1;\n"), [format!("    g();\n    if (n) goto out;\n{START}    v = 1;\n")]);
        assert_eq!(spots("    g();\n    top: n = 2;\n    v = 1;\n"), [format!("    g();\n    top: n = 2;\n{START}    v = 1;\n")]);
        assert!(spots("    v = i;\n").is_empty());
        // a return that does not read a local counter hides nothing
        assert_eq!(spots("    if (n) return 0;\n    v = 1;\n"), [format!("{START}    if (n) return 0;\n    v = 1;\n")]);
    }

    #[test]
    fn only_a_plain_local_moves() {
        let count = |decl: &str, call: &str| variants(&cs(&format!("void f(s32 *p) {{\n{decl}    s32 v;\n\n    {call};\n    v = 1;\n    for (i = 0; i < 3; i++) {{\n    }}\n}}\n")), &cs("f")).len();
        assert_eq!(count("    s32 i;\n", "g()"), 2);
        assert_eq!(count("", "g()"), 0);
        assert_eq!(count("    static s32 i;\n", "g()"), 0);
        assert_eq!(count("    s32 i;\n", "g(&i)"), 0);
    }
}
