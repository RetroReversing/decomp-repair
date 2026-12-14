//! Rust-only repair: a pointer parameter tested for equality against another value, kept alive past the end of the
//! function by a dead copy into a local (or another pointer parameter) that is already used elsewhere.
//!
//! GCC's cse makes the two sides of an `==` that holds one equivalence class, and from then on writes every use of
//! either side as the class's canonical register (cse.c `make_regs_eqv`). The register that was in the table first
//! (the comparison's first operand) stays canonical unless the other one lives *beyond the current cse block*. So
//! `if (gCurrent == obj) { ... obj->a ... }` reads `obj`'s fields through the register `gCurrent` was loaded into
//! whenever the whole remaining life of `obj` sits on the path cse follows (an `if`/`else` whose second arm is
//! reached by one jump past a barrier), while the target kept `obj` (its own register, copied from `$a0` at the
//! entry) and wrote `bne $gcur, $obj`. Writing the comparison the other way round keeps `obj` but swaps the
//! branch's operands; neither spelling of the condition reaches the target.
//!
//! A later use of `obj` that the compiler deletes after cse gives it the target's lifetime: `local = obj;` at the end
//! of the function, into a local that has other uses (a fresh local's lone set is deleted by jump.c before cse ever
//! sees it), survives jump and both cse passes and is removed by flow as a dead store, so it emits nothing. A
//! 29-instruction SN GCC 2.8.1 -O2 setter (store four fields, then `if (gCur == obj)` call a function with the
//! object's fields, NULL arguments when a pointer field is NULL) went 300 -> 0 with this copy and the shared call
//! written in each arm (`call_into_each_arm`); each step alone was 300 and 640, so the pair is offered as one child.
use super::integer_repair_support::view;
use super::pattern_repairs::re;
use super::wave5_l_util::Text;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "compared_param_lifetime_tail",
    families: &["compared_param_lifetime_tail"],
    needs: &["source", "name"],
    order: 21,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "compared_param_lifetime_tail";
const IDENT: &str = r"[A-Za-z_]\w*";
/// At most this many receivers per compared parameter.
const RECEIVERS: usize = 3;
/// At most this many children in all.
const LIMIT: usize = 12;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `(type, name)` of each pointer declaration in `list` (a parameter list split at commas, or one declaration).
fn pointer_decl(decl: &str) -> Option<(String, String)> {
    let decl = decl.trim();
    let star = decl.rfind('*')?;
    let name = decl[star + 1..].trim();
    if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') || name.chars().next()?.is_ascii_digit() {
        return None;
    }
    let ty = decl[..=star].trim();
    if ty.contains('(') || ty.contains('[') || ty.starts_with("static") || ty.starts_with("extern") {
        return None;
    }
    Some((ty.to_string(), name.to_string()))
}

/// The function's pointer parameters and its pointer locals declared at the top of the body.
fn pointers(clean: &[char], opening: usize, body: &[char]) -> (Vec<(String, String)>, Vec<(String, String)>) {
    let head: String = st(&clean[..opening]);
    let close = head.rfind(')');
    let open = close.and_then(|c| head[..c].rfind('('));
    let params = match (open, close) {
        (Some(o), Some(c)) => head[o + 1..c].split(',').filter_map(pointer_decl).collect(),
        _ => vec![],
    };
    let mut locals = vec![];
    let decl = re(&format!(r"\s*((?:(?:const|volatile|unsigned|signed|struct|union)\s+)*{IDENT}(?:\s*\*)+\s*{IDENT})\s*;"));
    let mut at = 0;
    let body_s: Text = body.to_vec();
    while at < body_s.len() {
        let Some(m) = decl.match_at(&body_s, at) else { break };
        let end = m[1].unwrap();
        if let Some(p) = pointer_decl(&st(&body_s[m[2].unwrap()..m[3].unwrap()])) {
            locals.push(p);
        }
        at = end;
    }
    (params, locals)
}

/// The pointer parameters that are the second operand of an `==`/`!=` whose first operand is something else.
fn compared(body: &[char], params: &[(String, String)]) -> Vec<(String, String)> {
    let cmp = re(&format!(r"({IDENT})\s*[!=]=\s*(?:\([^()]*\)\s*)?({IDENT})\b"));
    let mut out: Vec<(String, String)> = vec![];
    for m in cmp.find_all(body) {
        let left = st(&body[m[2].unwrap()..m[3].unwrap()]);
        let right = st(&body[m[4].unwrap()..m[5].unwrap()]);
        if left == right || left == "NULL" || params.iter().any(|(_, n)| *n == left) {
            continue;
        }
        if let Some(p) = params.iter().find(|(_, n)| *n == right) {
            if !out.contains(p) {
                out.push(p.clone());
            }
        }
    }
    out
}

/// `source` with `receiver = (type)param;` written just before the function's closing brace.
fn with_tail(source: &[char], name: &[char], receiver: &(String, String), param: &(String, String)) -> Option<Text> {
    let part = view(source, name)?;
    let close = part.clean[..part.end.min(part.clean.len())].iter().rposition(|c| *c == '}')?;
    if close <= part.opening {
        return None;
    }
    let value = if receiver.0 == param.0 || param.0.replace(' ', "") == "void*" || receiver.0.replace(' ', "") == "void*" {
        param.1.clone()
    } else {
        format!("({}){}", receiver.0, param.1)
    };
    let mut at = close;
    while at > 0 && matches!(source[at - 1], ' ' | '\t') {
        at -= 1;
    }
    let mut out = source[..at].to_vec();
    if out.last() != Some(&'\n') {
        out.push('\n');
    }
    out.extend(cs(&format!("    {} = {};\n", receiver.1, value)));
    out.extend_from_slice(&source[at..]);
    Some(out)
}

/// The call written once after an `if` block with no `else`, as the last statement of the enclosing block, written at
/// the end of the `if` block and in a new `else` (the two calls are cross-jumped back into one `jal`).
/// `call_into_each_arm` covers an `if`/`else` chain; this is the one-armed form m2c gives a defaulting `if`.
fn call_into_if_else(source: &[char], from: usize, to: usize) -> Vec<Text> {
    let src = st(source);
    let lines: Vec<&str> = src.split_inclusive('\n').collect();
    let call = regex_lite_call();
    let mut out = vec![];
    let first = source[..from].iter().filter(|c| **c == '\n').count();
    let last = source[..to].iter().filter(|c| **c == '\n').count();
    for i in first.max(1)..lines.len().saturating_sub(2).min(last + 1) {
        let close = lines[i];
        let stmt = lines[i + 1];
        let after = lines[i + 2].trim_start();
        if close.trim() != "}" || !after.starts_with('}') {
            continue;
        }
        let ind = &close[..close.len() - close.trim_start().len()];
        if !stmt.starts_with(ind) || stmt[ind.len()..].starts_with([' ', '\t']) || !call(stmt.trim()) {
            continue;
        }
        // The `{` this `}` closes: the nearest earlier line at the same indentation.
        let Some(open) = (0..i).rev().find(|&j| lines[j].starts_with(ind) && !lines[j][ind.len()..].starts_with([' ', '\t']) && !lines[j].trim().is_empty()) else { continue };
        let head = lines[open].trim();
        if !(head.starts_with("if ") || head.starts_with("if(")) || !head.ends_with('{') {
            continue;
        }
        let inner = format!("{ind}    {}\n", stmt.trim());
        let mut text = String::new();
        for (j, l) in lines.iter().enumerate() {
            if j == i {
                text.push_str(&inner);
                text.push_str(&format!("{ind}}} else {{\n"));
                text.push_str(&inner);
                text.push_str(l);
            } else if j != i + 1 {
                text.push_str(l);
            }
        }
        out.push(cs(&text));
    }
    out
}

/// A one-line call statement `f(...);` that is not a keyword.
fn regex_lite_call() -> impl Fn(&str) -> bool {
    let call = re(&format!(r"({IDENT})\s*\(.*\)\s*;"));
    move |s: &str| {
        let t = cs(s);
        let Some(m) = call.match_at(&t, 0) else { return false };
        let callee = st(&t[m[2].unwrap()..m[3].unwrap()]);
        m[1] == Some(t.len()) && !matches!(callee.as_str(), "if" | "while" | "for" | "switch" | "return" | "sizeof")
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = part.body();
    let (params, locals) = pointers(&part.clean, part.opening, body);
    let targets = compared(body, &params);
    if targets.is_empty() {
        return vec![];
    }
    let used = |n: &str| re(&format!(r"\b{n}\b")).find_all(body).len() > 1;
    // `call_into_each_arm`'s children: the shared call written in each arm, which this copy pays off with.
    let mut arms: Vec<Text> = super::call_into_each_arm::variants(source, name).unwrap_or_default().into_iter().map(|(_, t)| t).collect();
    arms.extend(call_into_if_else(source, part.opening, part.end));
    let mut out: Vec<(Text, Text)> = vec![];
    for param in &targets {
        let receivers: Vec<&(String, String)> = locals
            .iter()
            .filter(|(_, n)| used(n))
            .chain(params.iter().filter(|(_, n)| *n != param.1 && used(n)))
            .take(RECEIVERS)
            .collect();
        for receiver in receivers {
            for base in std::iter::once(source.to_vec()).chain(arms.iter().cloned()) {
                if let Some(child) = with_tail(&base, name, receiver, param) {
                    if child != source && !out.iter().any(|(_, t)| *t == child) {
                        out.push((cs(FAMILY), child));
                    }
                }
                if out.len() >= LIMIT {
                    return out;
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "compared_param_lifetime_tail.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(void *obj, s32 *t, s16 a, s32 *c) {\n    s32 *p;\n    s32 *q;\n\n    *(s16 *)((s8 *)obj + 0x24) = a;\n    p = t;\n    if (gCur == obj) {\n        if ((p == NULL) || (q = c, (*p == 0))) {\n            p = NULL;\n            q = NULL;\n        }\n        g(p, *(s16 *)((s8 *)obj + 0x24), q);\n    }\n}\n";

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn copies_the_compared_parameter_at_the_end() {
        let out = run(SRC);
        assert!(out.iter().any(|t| t.ends_with("        g(p, *(s16 *)((s8 *)obj + 0x24), q);\n    }\n    p = obj;\n}\n")), "{out:?}");
    }

    #[test]
    fn offers_the_copy_with_the_call_in_each_arm_as_one_child() {
        let out = run(SRC);
        let both = "            q = NULL;\n            g(p, *(s16 *)((s8 *)obj + 0x24), q);\n        } else {\n            g(p, *(s16 *)((s8 *)obj + 0x24), q);\n        }\n    }\n    p = obj;\n}\n";
        assert!(out.iter().any(|t| t.ends_with(both)), "{out:?}");
    }

    #[test]
    fn casts_into_a_receiver_of_another_type() {
        let src = "void f(Obj *obj, s32 *t) {\n    if (gCur == obj) {\n        g(t, obj->a);\n    }\n    g(t, 0);\n}\n";
        let out = run(src);
        assert!(out.iter().any(|t| t.contains("    t = (s32 *)obj;\n}\n")), "{out:?}");
    }

    #[test]
    fn leaves_a_parameter_that_is_the_first_operand_or_never_compared() {
        assert!(run(&SRC.replace("gCur == obj", "obj == gCur")).is_empty());
        assert!(run(&SRC.replace("if (gCur == obj)", "if (gCur)")).is_empty());
        assert!(run("void f(void *obj) {\n    if (gCur == obj) {\n        g();\n    }\n}\n").is_empty());
    }
}
