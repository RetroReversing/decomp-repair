//! Rust-only repair: the prototype of an unmatched callee m2c declared `M2C_UNK f();`, read from its calls.
//!
//! Without a prototype C promotes every `float` argument to a double, but the target passes them as singles
//! (`mfc1 $a1, $f20`, `swc1 $f22, 0x10($sp)`), so the callee has one: `f(s32, f32, void *, ...)`, its types those
//! of the variables and casts each call hands it, its parameters the ones every call gives (the shortest call) and
//! `...` when some call gives more, which is how a trailing `(f64)` stays a double. Case: an N64 model drawer
//! (IDO 5.3 -O2), 5748 -> 3205. The rule `m2c_float_arguments_variadic_callee_prototype` is this for one list of
//! arguments; a JSON rule cannot write a list from the declared types of a variable number of them.
use super::csource::{blank, splitlines, strip};
use super::integer_repair_support::{calls, edit, split_args, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, Edit};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "unprototyped_float_call_prototype";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 91,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// Whether the target passes a single to `callee`: `mfc1` into an argument register, or `swc1` into an outgoing
/// slot, in the run before a call of it (or its delay slot).
fn passes_singles(asm: &[char], callee: &str) -> bool {
    let comment = re(r"/\*.*?\*/");
    let lines: Vec<String> = splitlines(asm)
        .into_iter()
        .map(|l| {
            let mut out = l.to_vec();
            while let Some(m) = comment.search(&out, 0) {
                out.drain(m[0].unwrap()..m[1].unwrap());
            }
            st(strip(&out))
        })
        .filter(|l| !l.is_empty())
        .collect();
    let single = re(r"^(?:mfc1[ \t]+\$a[1-3][ \t]*,|swc1[ \t]+\$\w+[ \t]*,[ \t]*0x[1-9a-fA-F][0-9a-fA-F]\(\$sp\))");
    lines.iter().enumerate().any(|(index, line)| {
        if line.strip_prefix("jal").is_none_or(|rest| rest.trim() != callee) {
            return false;
        }
        let before = lines[..index]
            .iter()
            .rev()
            .take_while(|l| !(l.ends_with(':') || l.starts_with('j') || l.starts_with('b')));
        before.chain(lines.get(index + 1)).any(|l| single.search(&cs(l), 0).is_some())
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Single,
    Double,
    Pointer,
    Integer,
}

impl Kind {
    fn text(self) -> &'static str {
        match self {
            Kind::Single => "f32",
            Kind::Double => "f64",
            Kind::Pointer => "void *",
            Kind::Integer => "s32",
        }
    }
}

fn kind(argument: &str, declared: &[(String, Kind)]) -> Kind {
    let a = argument.trim();
    if a.starts_with("(f32)") || a.starts_with("(float)") {
        return Kind::Single;
    }
    if a.starts_with("(f64)") || a.starts_with("(double)") {
        return Kind::Double;
    }
    if a.starts_with('&') || a.starts_with('"') {
        return Kind::Pointer;
    }
    if re(r"\A-?(?:\d+\.\d*|\.\d+)[fF]\Z").match_at(&cs(a), 0).is_some() {
        return Kind::Single;
    }
    declared.iter().find(|(n, _)| n == a).map_or(Kind::Integer, |(_, k)| *k)
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if asm.is_empty() {
        return vec![];
    }
    // The parameters and locals of the function, by the type each was declared with.
    let head = slice(&part.clean, 0, part.opening);
    let head_start = head.iter().rposition(|&c| c == '}' || c == ';').map_or(0, |i| i + 1);
    let mut declared: Vec<(String, Kind)> = vec![];
    let spelled = re(&format!(
        r"(?<![\w.>])(?:(?:const|volatile|static|register|unsigned|signed|struct|union)[ \t]+)*({IDENT})[ \t]*(\**)[ \t]*(?<![\w.>])({IDENT})[ \t]*(\[[^\]]*\])?(?=[ \t]*[;,)=])"
    ));
    for m in finditer(&spelled, &part.clean, head_start, part.end) {
        let ty = st(group(&part.clean, &m, 1));
        if ["return", "goto", "case", "else", "sizeof"].contains(&ty.as_str()) {
            continue;
        }
        let pointer = m[4].is_some_and(|_| !group(&part.clean, &m, 2).is_empty()) || m[8].is_some();
        let k = match ty.as_str() {
            _ if pointer => Kind::Pointer,
            "f32" | "float" => Kind::Single,
            "f64" | "double" => Kind::Double,
            _ => Kind::Integer,
        };
        declared.push((st(group(&part.clean, &m, 3)), k));
    }
    let outside = blank(source);
    let prototype = re_m(&format!(r"^[ \t]*(?:extern[ \t]+)?({IDENT})[ \t]*(\**)[ \t]*(?<![\w.>])({IDENT})[ \t]*\(([ \t]*)\)[ \t]*;"));
    let mut out: Vec<(String, Text)> = vec![];
    let mut all: Vec<Vec<Edit>> = vec![vec![], vec![]];
    let mut shaped = 0;
    for m in finditer(&prototype, &outside, 0, part.opening) {
        let callee = st(group(&outside, &m, 3));
        let spans = calls(&part, &cs(&callee));
        if spans.is_empty() || !passes_singles(asm, &callee) {
            continue;
        }
        let lists: Vec<Vec<String>> = spans
            .iter()
            .map(|&(s, e)| {
                let inner = slice(&part.clean, s, e);
                split_args(inner).into_iter().map(|(a, b)| st(strip(&inner[a..b]))).collect()
            })
            .collect();
        let least = lists.iter().map(Vec::len).min().unwrap_or(0);
        let most = lists.iter().map(Vec::len).max().unwrap_or(0);
        if least == 0 {
            continue;
        }
        let kinds: Vec<Kind> = (0..least)
            .map(|p| {
                let found: Vec<Kind> = lists.iter().map(|l| kind(&l[p], &declared)).collect();
                [Kind::Single, Kind::Double, Kind::Pointer]
                    .into_iter()
                    .find(|k| found.contains(k))
                    .unwrap_or(Kind::Integer)
            })
            .collect();
        if !kinds.contains(&Kind::Single) {
            continue;
        }
        // A result nobody reads is `void`: every call starts its own statement.
        let discarded = spans.iter().all(|&(s, _)| {
            let before = slice(&part.clean, part.opening, s);
            re(&format!(r"(?:[;{{}}]|\)\s|else\s)\s*{}\s*\(\Z", st(&escape(&cs(&callee)))))
                .search(before, before.len().saturating_sub(120))
                .is_some()
        });
        let ret = st(group(&outside, &m, 1));
        let stars = st(group(&outside, &m, 2));
        let ret = if ret == "M2C_UNK" && stars.is_empty() && discarded { "void".to_string() } else { format!("{ret}{}{stars}", if stars.is_empty() { "" } else { " " }) };
        let list: Vec<&str> = kinds.iter().map(|k| k.text()).collect();
        let exact = format!("{ret} {callee}({});", list.join(", "));
        let variadic = if most > least { format!("{ret} {callee}({}, ...);", list.join(", ")) } else { exact.clone() };
        let (from, to) = (m[0].unwrap(), m[1].unwrap());
        let lead = outside[from..to].iter().take_while(|c| c.is_whitespace()).count();
        let forms = [variadic, exact];
        for (slot, text) in forms.iter().enumerate() {
            let change = (from + lead, to, cs(text));
            all[slot].push(change.clone());
            let child = (FAMILY.to_string(), edit(source, &[change]));
            if !out.contains(&child) {
                out.push(child);
            }
        }
        shaped += 1;
    }
    if shaped > 1 {
        for edits in &all {
            let child = (FAMILY.to_string(), edit(source, edits));
            if !out.contains(&child) {
                out.insert(0, child);
            }
        }
    }
    out.truncate(8);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unprototyped_float_call_prototype.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "M2C_UNK draw();\n\nvoid f(s32 arg0, u8 *arg1) {\n    f32 x;\n    s32 n;\n    f32 y;\n\n    draw(n, x, arg1, y, (f64) x);\n    draw(n, x, arg1, y);\n}\n";
    const ASM: &str = "  mfc1 $a1, $f20\n  jal draw\n   nop\n";

    #[test]
    fn writes_the_types_of_the_shortest_call_and_an_ellipsis() {
        let out = variants(&cs(SOURCE), &cs("f"), &cs(ASM));
        let first = st(&out[0].1);
        assert!(first.contains("void draw(s32, f32, void *, f32, ...);"), "{first}");
        assert!(st(&out[1].1).contains("void draw(s32, f32, void *, f32);"));
    }

    #[test]
    fn needs_the_target_to_pass_a_single() {
        assert!(variants(&cs(SOURCE), &cs("f"), &cs("jal draw\n nop\n")).is_empty());
    }
}
