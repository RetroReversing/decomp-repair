//! statement_macro_expand.py: a function-like `#define` used inside the function, written out where it is used.
//! Added since: an object-like `#define OFF (expr)` of the source is written out too. While the body says `OFF`, no record
//! repair sees the subscript it stands for.
use super::csource::{find, strip};
use super::pattern_repairs::{close_paren, find_text, finditer, group, re, re_m, slice};
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "statement_macro_expand";
const ID: &str = r"[A-Za-z_]\w*";
const MAX_DEPTH: usize = 4;

struct Macro {
    name: Text,
    params: Vec<Text>,
    body: Text,
    define: Text,
}

fn replace_first_empty(text: &[char], needle: &[char]) -> Text {
    match find_text(text, needle, 0) {
        Some(i) => [&text[..i], &text[i + needle.len()..]].concat(),
        None => text.to_vec(),
    }
}

/// `_macros(source, upto)`: the function-like macros defined before `upto`, in first-defined order, a redefinition
/// replacing the earlier entry in place.
fn macros(source: &[char], upto: usize) -> Vec<Macro> {
    let define = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({ID})\(([^)]*)\)[ \t]*((?:[^\n\\]|\\\n)*)$"));
    let ident = re(&format!(r"{ID}\Z"));
    let mut found: Vec<Macro> = vec![];
    for hit in finditer(&define, source, 0, upto) {
        let mut body = Vec::new();
        let raw = group(source, &hit, 3);
        let mut i = 0;
        while i < raw.len() {
            if raw[i] == '\\' && raw.get(i + 1) == Some(&'\n') {
                body.push(' ');
                i += 2;
            } else {
                body.push(raw[i]);
                i += 1;
            }
        }
        let body = strip(&body).to_vec();
        let raw_params = group(source, &hit, 2);
        let params: Vec<Text> = if strip(raw_params).is_empty() {
            vec![]
        } else {
            raw_params.split(|&c| c == ',').map(|p| strip(p).to_vec()).filter(|p| !p.is_empty()).collect()
        };
        if find_text(raw_params, &cs("..."), 0).is_some() || body.contains(&'#') || params.iter().any(|p| ident.match_at(p, 0).is_none()) {
            continue;
        }
        let m = Macro { name: group(source, &hit, 1).to_vec(), params, body, define: slice(source, hit[0].unwrap(), hit[1].unwrap()).to_vec() };
        match found.iter_mut().find(|f| f.name == m.name) {
            Some(slot) => *slot = m,
            None => found.push(m),
        }
    }
    found
}

/// The source's object-like macros whose replacement is an expression: balanced brackets, no braces, semicolons or `#`.
fn objects(source: &[char], upto: usize) -> Vec<Macro> {
    let define = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({ID})(?![\w(])[ \t]+([^\n\\]+?)[ \t]*$"));
    let comment = re(r"/\*.*?\*/|//.*");
    let mut found: Vec<Macro> = vec![];
    for hit in finditer(&define, source, 0, upto) {
        let body = strip(&super::csource::sub(&comment, group(source, &hit, 2), &[])).to_vec();
        let depth = body.iter().try_fold(0i32, |depth, &c| {
            let depth = depth + i32::from(c == '(' || c == '[') - i32::from(c == ')' || c == ']');
            (depth >= 0 && !"{};#=\"".contains(c)).then_some(depth)
        });
        if body.is_empty() || depth != Some(0) {
            continue;
        }
        let m = Macro { name: group(source, &hit, 1).to_vec(), params: vec![], body, define: slice(source, hit[0].unwrap(), hit[1].unwrap()).to_vec() };
        match found.iter_mut().find(|f| f.name == m.name) {
            Some(slot) => *slot = m,
            None => found.push(m),
        }
    }
    found
}

/// Each object-like macro of `defs` written out in `text`, parenthesised unless it is one word or already is.
fn expand_objects(text: &[char], defs: &[Macro]) -> Text {
    let word = re(&format!(r"(?<![\w.])(?<!->)({ID})\b"));
    let mut out = text.to_vec();
    for _ in 0..MAX_DEPTH {
        let next = super::csource::sub_with(&word, &out, |t, m| {
            let w = group(t, m, 1);
            match defs.iter().find(|d| d.name == w) {
                Some(d) => {
                    let whole = d.body.first() == Some(&'(') && close_paren(&d.body, 0) == Some(d.body.len());
                    if whole || d.body.iter().all(|c| c.is_alphanumeric() || *c == '_') {
                        d.body.clone()
                    } else {
                        [&['('][..], &d.body, &[')']].concat()
                    }
                }
                None => w.to_vec(),
            }
        });
        if next == out {
            break;
        }
        out = next;
    }
    out
}

/// `_arguments(text, at)`: the arguments of the call whose `(` is at `at` and the position after its `)`.
fn arguments(text: &[char], at: usize) -> Option<(Vec<Text>, usize)> {
    let end = close_paren(text, at)?;
    let (mut args, mut depth, mut start) = (vec![], 0i32, at + 1);
    for pos in at + 1..end.saturating_sub(1) {
        let c = text[pos];
        if "([{".contains(c) {
            depth += 1;
        } else if ")]}".contains(c) {
            depth -= 1;
        } else if c == ',' && depth == 0 {
            args.push(strip(&text[start..pos]).to_vec());
            start = pos + 1;
        }
    }
    args.push(strip(slice(text, start, end - 1)).to_vec());
    Some((args, end))
}

/// `_expand(text, macros, depth)`.
fn expand(text: &[char], defs: &[Macro], depth: usize) -> Option<Text> {
    if depth > MAX_DEPTH {
        return None;
    }
    let (mut out, mut pos) = (vec![], 0);
    let call_re = re(&format!(r"(?<![\w.>])({ID})\s*\("));
    // The preprocessor replaces a parameter wherever it is a whole token, member names after `->` or `.` included
    // (`obj->field` with a `field` parameter); only the macro *calls* below skip member names.
    let word = re(&format!(r"(?<!\w)({ID})\b"));
    for call in call_re.find_all(text) {
        let (cstart, cend) = (call[0].unwrap(), call[1].unwrap());
        let Some(def) = defs.iter().find(|d| d.name == group(text, &call, 1)) else { continue };
        if cstart < pos {
            continue;
        }
        let (mut args, end) = arguments(text, cend - 1)?;
        if def.params.is_empty() && args == vec![Vec::<char>::new()] {
            args = vec![];
        }
        if args.len() != def.params.len() {
            return None;
        }
        let replaced = super::csource::sub_with(&word, &def.body, |t, m| {
            let w = group(t, m, 1);
            match def.params.iter().rposition(|p| p == w) {
                Some(k) => args[k].clone(),
                None => w.to_vec(),
            }
        });
        let nested = expand(&replaced, defs, depth + 1)?;
        out.extend_from_slice(&text[pos..cstart]);
        out.extend(nested);
        pos = end;
    }
    out.extend_from_slice(&text[pos.min(text.len())..]);
    Some(out)
}

/// `text` with each line that expansion wrote (not one of `original`'s) laid out one statement a line: a macro's
/// block comes out on the line of its use, and every repair that reads statements by line then has nothing to match
/// (nine `LOOP(a, b)` uses of a saved best: 2300, the rule that reads them 0 once laid out).
fn one_statement_a_line(text: &[char], original: &[char]) -> Text {
    let original: Vec<&[char]> = original.split(|&c| c == '\n').collect();
    let lines: Vec<Text> = text
        .split(|&c| c == '\n')
        .map(|line| {
            if original.contains(&line) || !line.contains(&'{') {
                return line.to_vec();
            }
            let indent: Text = line.iter().copied().take_while(|c| c.is_whitespace()).collect();
            let (mut out, mut current): (Vec<(usize, Text)>, Text) = (vec![], vec![]);
            let (mut depth, mut parens, mut quote, mut escaped) = (0usize, 0i32, None, false);
            for &c in strip(line) {
                current.push(c);
                if let Some(q) = quote {
                    if !escaped && c == q {
                        quote = None;
                    }
                    escaped = !escaped && c == '\\';
                    continue;
                }
                match c {
                    '"' | '\'' => quote = Some(c),
                    '(' => parens += 1,
                    ')' => parens -= 1,
                    '{' | ';' if parens == 0 => {
                        out.push((depth, strip(&current).to_vec()));
                        current.clear();
                        depth += usize::from(c == '{');
                    }
                    '}' if parens == 0 => {
                        current.pop();
                        if !strip(&current).is_empty() {
                            out.push((depth, strip(&current).to_vec()));
                        }
                        depth = depth.saturating_sub(1);
                        out.push((depth, cs("}")));
                        current.clear();
                    }
                    _ => {}
                }
            }
            if !strip(&current).is_empty() {
                out.push((depth, strip(&current).to_vec()));
            }
            if out.len() < 2 {
                return line.to_vec();
            }
            let mut joined: Vec<(usize, Text)> = vec![];
            for (level, statement) in out {
                let word: String = statement.iter().take_while(|c| c.is_alphanumeric()).collect();
                match joined.last_mut() {
                    Some(last) if last.1 == cs("}") && (word == "while" || word == "else") => {
                        last.1.push(' ');
                        last.1.extend(statement);
                    }
                    _ => joined.push((level, statement)),
                }
            }
            joined
                .into_iter()
                .map(|(level, statement)| [&indent[..], &cs(&"    ".repeat(level)), &statement[..]].concat())
                .collect::<Vec<_>>()
                .join(&'\n')
        })
        .collect();
    lines.join(&'\n')
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let defs = macros(source, sp.0);
    let constants = objects(source, sp.0);
    let text = slice(source, sp.0, sp.1);
    let used = |m: &Macro, call: &str| re(&format!(r"(?<![\w.>]){}{call}", escape(&m.name).iter().collect::<String>())).search(text, 0).is_some();
    let calls = defs.iter().any(|m| used(m, r"\s*\("));
    if !calls && !constants.iter().any(|m| used(m, r"\b")) {
        return vec![];
    }
    let expanded = if calls { expand(text, &defs, 0) } else { Some(text.to_vec()) };
    let Some(expanded) = expanded.map(|t| expand_objects(&t, &constants)) else { return vec![] };
    if expanded == text {
        return vec![];
    }
    let mut child = source[..sp.0].to_vec();
    child.extend(expanded);
    child.extend_from_slice(&source[sp.1.min(source.len())..]);
    for m in &defs {
        let without = replace_first_empty(&child, &m.define);
        let call = re(&format!(r"(?<![\w.>#]){}\s*\(", escape(&m.name).iter().collect::<String>()));
        if call.search(&without, 0).is_none() {
            child = without;
        }
    }
    for m in &constants {
        let without = replace_first_empty(&child, &m.define);
        if re(&format!(r"(?<![\w.>]){}\b", escape(&m.name).iter().collect::<String>())).search(&without, 0).is_none() {
            child = without;
        }
    }
    let laid_out = one_statement_a_line(&child, source);
    let mut out = vec![(FAMILY.to_string(), child)];
    if laid_out != out[0].1 {
        out.push((FAMILY.to_string(), laid_out));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "statement_macro_expand.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_object_like_define_is_written_out_with_the_macro_that_takes_it() {
        let src = "#define FLT(sym, o) (*(f32 *)((sym) + (o)))\n#define OFF ((s32)arg0 * 0x30)\nvoid f(u8 arg0) {\n    FLT(D_1, OFF) = 0.0f;\n}\n";
        let out: String = variants(&cs(src), &cs("f")).remove(0).1.into_iter().collect();
        assert!(out.contains("(*(f32 *)((D_1) + (((s32)arg0 * 0x30)))) = 0.0f;") && !out.contains("define"), "{out}");
    }

    #[test]
    fn a_statement_macro_is_also_written_one_statement_a_line() {
        let src = "#define LOOP(n) \\\n    if (n > 0) { \\\n        do { g(); i++; } while (i < n); \\\n    }\nvoid f(int n) {\n    int i = 0;\n    LOOP(n)\n}\n";
        let out = variants(&cs(src), &cs("f"));
        let laid: String = out[1].1.iter().collect();
        assert!(laid.contains("    if (n > 0) {\n        do {\n            g();\n            i++;\n        } while (i < n);\n    }\n"), "{laid}");
    }
}
