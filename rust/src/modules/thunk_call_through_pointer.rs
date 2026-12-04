//! Rust-only repair: a call to a function named by its address, written as the call through the pointer it was.
//!
//! agbcc calls through a pointer with `bl _call_via_rN`, a libgcc thunk of two instructions. A split that names it by
//! its address leaves the decompiler a plain call (`if (self->update != 0) { sub_08001234(); }`), which loads the
//! pointer into r0 where the target has it in r1 (r0 holds `self`, the argument): a register-only near miss. The
//! pointer is the one the block just tested, or the one just stored (`self->update = &sub_08005678; sub_08001234();`,
//! also what m2c writes when it resolves the pointer to the symbol: `self->update = sub_08005678; sub_08005678();`).
//! Nine near misses of one GBA game had this shape; no family wrote the indirect call.
//!
//! One child per call, pointer and argument list (the call's own, or the leading parameters when it has none), as
//! `((void (*)()) (pointer))(arguments)`; first, every call of one name at once.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, group, re, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "thunk_call_through_pointer",
    families: &["thunk_call_through_pointer"],
    needs: &["source", "name"],
    order: 22,
    lanes: &["draft", "beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "thunk_call_through_pointer";
const PARAMETERS: usize = 3;
const POINTERS: usize = 3;
const LIMIT: usize = 16;
const ADDRESS_NAME: &str = r"(?:(?:sub|func)_[0-9A-Fa-f]{7,8}|_call_via_r[0-9]+(?:_[0-9A-Fa-f]+)?)";
type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

struct Call {
    start: usize,
    /// Just past the argument list's `)`.
    end: usize,
    callee: String,
    arguments: String,
    value: bool,
}

/// The parameters' names, read from the definition's list; stops at one that can't be named.
fn parameters(t: &[char], opening: usize) -> Vec<String> {
    let Some(closing) = t[..opening].iter().rposition(|&c| c == ')') else { return vec![] };
    let mut depth = 0i64;
    let Some(open) = (0..=closing).rev().find(|&i| {
        match t[i] {
            ')' => depth += 1,
            '(' => depth -= 1,
            _ => {}
        }
        depth == 0
    }) else {
        return vec![];
    };
    let mut names = vec![];
    for piece in s(&t[open + 1..closing]).split(',') {
        if piece.contains('(') {
            break;
        }
        let word = piece.trim().rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next().unwrap_or("").to_string();
        if word.is_empty() || word == "void" {
            break;
        }
        names.push(word);
    }
    names
}

fn calls(t: &[char], top: usize, end: usize, name: &str) -> Vec<Call> {
    let rx = re(&format!(r"(?<![\w.>&])\b({ADDRESS_NAME})\s*\("));
    let body = &t[top..end];
    let mut out = vec![];
    for hit in rx.find_all(body) {
        let callee = s(group(body, &hit, 1));
        if callee == name {
            continue;
        }
        let (a, b) = span(&hit, 0);
        let (start, open) = (top + a, top + b - 1);
        let Some(after) = close(t, open, '(', ')') else { continue };
        if !s(&t[after..end]).trim_start().starts_with(';') {
            continue;
        }
        let before = s(&t[top..start]);
        let before = before.trim_end();
        let value = before.ends_with('=') || before.ends_with("return");
        if !value && !(before.is_empty() || before.ends_with([';', '{', '}', ')']) || before.ends_with("else")) {
            continue;
        }
        let arguments = s(&t[open + 1..after - 1]).trim().to_string();
        out.push(Call { start, end: after, callee, arguments, value });
    }
    out
}

/// `condition` split at its top-level `&&`.
fn conjuncts(condition: &str) -> Vec<String> {
    let chars: Vec<char> = condition.chars().collect();
    let (mut depth, mut from, mut out) = (0i64, 0usize, vec![]);
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '&' if depth == 0 && chars.get(i + 1) == Some(&'&') => {
                out.push(s(&chars[from..i]));
                from = i + 2;
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
    out.push(s(&chars[from..]));
    out
}

/// The expression a test of one value reads: `E != 0`, `NULL != E` or a bare `E`; `None` for any other comparison.
fn tested(condition: &str) -> Option<String> {
    let c = condition.trim();
    let zero = |w: &str| matches!(w.trim(), "0" | "NULL");
    let comparison = |e: &str| {
        let flat = e.replace("->", "");
        ["==", "!=", "<", ">", "||", "?"].iter().any(|op| flat.contains(op))
    };
    // A cast's `*)` and a type argument hold no comparison, so the operators above are only the condition's own.
    let value = if let Some((left, right)) = c.split_once("!=") {
        if zero(right) {
            left.trim()
        } else if zero(left) {
            right.trim()
        } else {
            return None;
        }
    } else {
        c
    };
    if value.is_empty() || value.starts_with('!') || comparison(value) || value.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if re(&format!(r"\b{ADDRESS_NAME}\s*\(")).find_all(&cs(value)).first().is_some() {
        return None;
    }
    Some(value.to_string())
}

/// The values tested by the `if`s around `at`, innermost first.
fn guards(source: &[char], t: &[char], top: usize, at: usize) -> Vec<String> {
    let body = &t[top..at];
    let mut out = vec![];
    for hit in re(r"\bif\s*\(").find_all(body).iter().rev() {
        let open = top + span(hit, 0).1 - 1;
        let Some(after) = close(t, open, '(', ')') else { continue };
        if after > at {
            continue;
        }
        let rest = (after..t.len()).find(|&k| !t[k].is_whitespace()).unwrap_or(t.len());
        let inside = if rest < t.len() && t[rest] == '{' {
            close(t, rest, '{', '}').is_some_and(|e| rest < at && at < e)
        } else {
            rest <= at && !t[rest..at].contains(&';')
        };
        if !inside {
            continue;
        }
        let blanked = s(&t[open + 1..after - 1]);
        let written = &source[open + 1..after - 1];
        let mut offset = 0;
        for part in conjuncts(&blanked) {
            let length = part.chars().count();
            if tested(&part).is_some() {
                if let Some(value) = tested(&s(&written[offset..offset + length])) {
                    out.push(value);
                }
            }
            offset += length + 2;
        }
    }
    out
}

/// `(place, symbol)` of the function addresses stored in memory earlier in `at`'s block or an enclosing one, last first.
fn stored(source: &[char], t: &[char], top: usize, at: usize) -> Vec<(String, String)> {
    let mut depth = 0i64;
    let (mut stop, mut out) = (at, vec![]);
    let rx = re(&format!(r"^\s*([^;{{}}=]*(?:->|\*|\[|\.)[^;{{}}=]*?)\s*=\s*(?:\([^;()]*(?:\([^;()]*\))?[^;()]*\)\s*)?&?\s*({ADDRESS_NAME})\s*;$"));
    let mut k = at;
    // Down to the body's own `{`, just before `top`, which ends nothing but starts the first statement.
    while k >= top {
        k -= 1;
        let c = t[k];
        if c == '}' {
            depth += 1;
        } else if c == '{' && depth > 0 {
            depth -= 1;
        }
        if matches!(c, ';' | '{' | '}') && depth == 0 {
            // The statement that ends just before `stop` starts after this character.
            let statement = &t[k + 1..stop];
            if let Some(hit) = rx.find_all(statement).first() {
                let (a, b) = span(hit, 1);
                out.push((s(&source[k + 1 + a..k + 1 + b]).trim().to_string(), s(group(statement, hit, 2))));
            }
            stop = k + 1;
        }
    }
    out
}

fn written(call: &Call, pointer: &str, arguments: &str) -> Text {
    let result = if call.value { "s32" } else { "void" };
    cs(&format!("(({result} (*)()) ({pointer}))({arguments})"))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let t = &part.clean;
    let (top, end) = (part.opening + 1, part.end.saturating_sub(1));
    let names = parameters(t, part.opening);
    // (call, the pointers it may have gone through, the argument lists to try)
    let mut sites: Vec<(Call, Vec<String>, Vec<String>)> = vec![];
    for call in calls(t, top, end, &s(name)) {
        let stores = stored(source, t, top, call.start);
        let mut pointers: Vec<String> = vec![];
        // A store of the very name called: the decompiler resolved the pointer.
        pointers.extend(stores.iter().filter(|(_, symbol)| *symbol == call.callee).map(|(place, _)| place.clone()).take(1));
        pointers.extend(guards(source, t, top, call.start));
        pointers.extend(stores.iter().map(|(place, _)| place.clone()));
        let mut seen = vec![];
        pointers.retain(|p| {
            let new = !seen.contains(p);
            seen.push(p.clone());
            new
        });
        pointers.truncate(POINTERS);
        if pointers.is_empty() {
            continue;
        }
        let arguments: Vec<String> = if call.arguments.is_empty() {
            let mut lists: Vec<String> = (1..=names.len().min(PARAMETERS)).map(|n| names[..n].join(", ")).collect();
            lists.push(String::new());
            lists
        } else {
            vec![call.arguments.clone()]
        };
        sites.push((call, pointers, arguments));
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let mut grouped: Vec<&str> = vec![];
    for (call, _, _) in &sites {
        let callee = call.callee.as_str();
        if grouped.contains(&callee) {
            continue;
        }
        grouped.push(callee);
        let edits: Vec<_> = sites
            .iter()
            .filter(|(c, _, _)| c.callee == callee)
            .map(|(c, p, a)| (c.start, c.end, written(c, &p[0], &a[0])))
            .collect();
        if edits.len() > 1 {
            out.push((cs(FAMILY), edit(source, &edits)));
        }
    }
    // Every call's first reading before any call's second.
    for p in 0..POINTERS {
        for a in 0..=PARAMETERS {
            for (call, pointers, arguments) in &sites {
                if let (Some(pointer), Some(list)) = (pointers.get(p), arguments.get(a)) {
                    out.push((cs(FAMILY), edit(source, &[(call.start, call.end, written(call, pointer, list))])));
                }
            }
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "thunk_call_through_pointer.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(src: &str) -> String {
        s(&variants(&cs(src), &cs("f"))[0].1)
    }

    #[test]
    fn calls_through_the_tested_pointer_with_the_parameter() {
        let src = "void f(void *self) {\n    if (M2C_FIELD(self, s32 *, 0x20) != 0) {\n        sub_08001234();\n    }\n}\n";
        assert_eq!(first(src), src.replace("sub_08001234();", "((void (*)()) (M2C_FIELD(self, s32 *, 0x20)))(self);"));
    }

    #[test]
    fn keeps_the_calls_arguments_and_a_value() {
        let src = "s32 f(void *self) {\n    s32 r = 0;\n    if (self->update)\n        r = sub_08001234(self);\n    return r;\n}\n";
        assert_eq!(first(src), src.replace("sub_08001234(self);", "((s32 (*)()) (self->update))(self);"));
    }

    #[test]
    fn calls_through_the_stored_pointer() {
        let src = "void f(void *self) {\n    self->draw = &sub_08002000;\n    self->update = &sub_08003000;\n    sub_08001234();\n}\n";
        assert_eq!(first(src), src.replace("sub_08001234();", "((void (*)()) (self->update))(self);"));
    }

    #[test]
    fn reads_a_resolved_pointer_back_from_its_store() {
        let src = "void f(void *self) {\n    self->update = (void *) sub_08003000;\n    self->draw = &sub_08002000;\n    sub_08003000();\n}\n";
        assert_eq!(first(src), src.replace("    sub_08003000();", "    ((void (*)()) (self->update))(self);"));
    }

    #[test]
    fn writes_both_calls_of_one_thunk_together() {
        let src = "void f(void *self) {\n    if (self->a != NULL) {\n        sub_08001234(self);\n    }\n    if (0 != self->b) {\n        sub_08001234(self);\n    }\n}\n";
        let both = src.replacen("sub_08001234(self);", "((void (*)()) (self->a))(self);", 1)
            .replacen("sub_08001234(self);", "((void (*)()) (self->b))(self);", 1);
        assert_eq!(first(src), both);
    }

    #[test]
    fn leaves_plain_calls_alone() {
        assert!(variants(&cs("void f(s32 a) {\n    sub_08001234(a);\n    if (a == 3) {\n        sub_08001234(a);\n    }\n}\n"), &cs("f")).is_empty());
        assert!(variants(&cs("void f(s32 a) {\n    if (a) {\n        a++;\n    }\n    helper(a);\n}\n"), &cs("f")).is_empty());
    }
}
