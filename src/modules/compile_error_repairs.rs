//! compile_error_repairs.py: repairs that a period compiler's own diagnostic points at, for m2c drafts that do not compile.
//! Public Python-named functions: `diagnostics`, `compact`, `repair`. `repair` takes `attempt >= 0`; a negative `attempt`
//! (Python indexes from the end) is handed back (`ni`). Tokens are `String`s, their positions code-point offsets.
use super::csource::{splitlines, strip};
use super::pattern_repairs::{finditer, group, py_int, re, re_m, slice};
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::sync::OnceLock;

type Text = Vec<char>;
type Edits = Vec<(usize, String)>;

const TOKEN: &str = r#"\s+|0[xX][0-9a-fA-F]+[uUlL]*|\d+(?:\.\d+)?[fFuUlL]*|[A-Za-z_]\w*|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|<<=|>>=|->|<<|>>|<=|>=|==|!=|&&|\|\||[-+*/%&|^]=|\+\+|--|."#;
const CAST_WORDS: [&str; 24] = [
    "s8", "s16", "s32", "s64", "u8", "u16", "u32", "u64", "f32", "f64", "int", "char", "short", "long", "unsigned", "signed",
    "float", "double", "void", "const", "volatile", "struct", "", "",
];
const SCALARS: [&str; 10] = ["f32", "f64", "s8", "u8", "s16", "u16", "s32", "u32", "s64", "u64"];

fn is_cast_word(t: &str) -> bool {
    !t.is_empty() && CAST_WORDS.contains(&t)
}

macro_rules! cached {
    ($name:ident, $pat:expr) => {
        fn $name() -> &'static Regex {
            static R: OnceLock<Regex> = OnceLock::new();
            R.get_or_init(|| re($pat))
        }
    };
}
cached!(re_token, TOKEN_X);
cached!(re_word_start, r#"[\w"']"#);
cached!(re_name, r"[A-Za-z_]\w*$");
cached!(re_binary, r"invalid operands to binary (\S+)");
cached!(re_diag, r"^func\.(c|sn\.i):(\d+): (.*)$");
cached!(re_ido, r"^cfe: Error: func\.c, line (\d+): (.*)$");
cached!(re_ido_operand, r"Unacceptable operand of '?([^'\s.]+)'?\.?$");
const TOKEN_X: &str = TOKEN;

struct Tokens {
    t: Vec<String>,
    starts: Vec<usize>,
    ends: Vec<usize>,
}

impl Tokens {
    fn new(text: &[char]) -> Tokens {
        let mut tk = Tokens { t: vec![], starts: vec![], ends: vec![] };
        for m in finditer(re_token(), text, 0, text.len()) {
            let (a, b) = (m[0].unwrap(), m[1].unwrap());
            if !text[a..b].iter().all(|&c| py_isspace(c)) {
                tk.t.push(text[a..b].iter().collect());
                tk.starts.push(a);
                tk.ends.push(b);
            }
        }
        tk
    }
    fn len(&self) -> usize {
        self.t.len()
    }
    fn at(&self, i: usize) -> &str {
        &self.t[i]
    }
    /// `tokens[i:i+n] == words`
    fn eq_at(&self, i: usize, words: &[&str]) -> bool {
        i + words.len() <= self.t.len() && words.iter().enumerate().all(|(k, w)| self.t[i + k] == *w)
    }
    fn is_s32_at(&self, i: usize) -> bool {
        self.eq_at(i, &["(", "s32", ")"])
    }
}

fn is_open(t: &str) -> bool {
    t == "(" || t == "["
}
fn is_close(t: &str) -> bool {
    t == ")" || t == "]"
}

fn starts_word(t: &str) -> bool {
    let c = cs(t);
    re_word_start().match_at(&c, 0).is_some()
}

fn matching(tk: &Tokens, index: usize) -> Option<usize> {
    let token = tk.at(index);
    let forward = is_open(token);
    let mut depth = 0i64;
    let mut i = index as isize;
    let end: isize = if forward { tk.len() as isize } else { -1 };
    let step: isize = if forward { 1 } else { -1 };
    while i != end {
        let t = tk.at(i as usize);
        if is_open(t) {
            depth += 1;
        } else if is_close(t) {
            depth -= 1;
        }
        if depth == 0 {
            return Some(i as usize);
        }
        i += step;
    }
    None
}

fn inner_is_cast(tk: &Tokens, a: usize, b: usize) -> bool {
    tk.t[a..b].iter().all(|t| is_cast_word(t) || t == "*")
}

fn is_cast(tk: &Tokens, close: usize) -> bool {
    match matching(tk, close) {
        Some(o) => close > o + 1 && tk.at(o) == "(" && inner_is_cast(tk, o + 1, close),
        None => false,
    }
}

fn operand_end(tk: &Tokens, i: usize) -> bool {
    if i == 0 {
        return false;
    }
    let last = tk.at(i - 1);
    if last == ")" {
        return !is_cast(tk, i - 1);
    }
    (starts_word(last) || last == "]") && !is_cast_word(last)
}

fn is_name(t: &str) -> bool {
    re_name().search(&cs(t), 0).is_some_and(|m| m[0] == Some(0)) && !is_cast_word(t)
}

fn in_type(tk: &Tokens, mut i: usize) -> bool {
    while i > 0 && tk.at(i - 1) == "*" {
        i -= 1;
    }
    i > 0 && is_cast_word(tk.at(i - 1))
}

fn atom_start(tk: &Tokens, end: usize) -> Option<usize> {
    let mut start = end;
    while start > 0 {
        let last = tk.at(start - 1);
        if is_close(last) {
            let opening = matching(tk, start - 1)?;
            start = opening;
            if start > 0 && is_name(tk.at(start - 1)) {
                return Some(start - 1);
            }
            if start > 0 && (tk.at(start - 1) == "]" || (tk.at(start - 1) == ")" && !is_cast(tk, start - 1))) {
                continue;
            }
            return Some(start);
        }
        if starts_word(last) {
            return Some(start - 1);
        }
        return None;
    }
    None
}

fn atom_before(tk: &Tokens, end: usize) -> Option<usize> {
    let mut start = atom_start(tk, end);
    while let Some(s) = start {
        if s > 0 && ["&", "*", "-", "~", "!"].contains(&tk.at(s - 1)) && !operand_end(tk, s - 1) && !in_type(tk, s - 1) {
            start = Some(s - 1);
        } else {
            break;
        }
    }
    start
}

fn atom_after(tk: &Tokens, start: usize) -> Option<usize> {
    let mut i = start;
    while i < tk.len() {
        let t = tk.at(i);
        if ["*", "&", "-", "!", "~", "+"].contains(&t) {
            i += 1;
        } else if t == "(" {
            match matching(tk, i) {
                Some(close) if inner_is_cast(tk, i + 1, close) && close > i + 1 => i = close + 1,
                _ => break,
            }
        } else {
            break;
        }
    }
    if i >= tk.len() {
        return None;
    }
    if tk.at(i) == "(" {
        i = matching(tk, i)? + 1;
    } else if starts_word(tk.at(i)) {
        i += 1;
    } else {
        return None;
    }
    while i < tk.len() && (tk.at(i) == "(" || tk.at(i) == "[") {
        i = matching(tk, i)? + 1;
    }
    Some(i)
}

fn binary_operators(tk: &Tokens, op: &str) -> Vec<usize> {
    (0..tk.len()).filter(|&i| tk.at(i) == op && operand_end(tk, i)).collect()
}

fn unary_operators(tk: &Tokens, op: &str) -> Vec<usize> {
    (0..tk.len()).filter(|&i| tk.at(i) == op && !operand_end(tk, i) && !in_type(tk, i)).collect()
}

fn siblings(op: &str) -> &'static [&'static str] {
    match op {
        "==" => &["!="],
        "+=" => &["-="],
        "<" => &[">", "<=", ">="],
        "*" => &["/", "%"],
        _ => &[],
    }
}

/// `places[attempt:]` for an `attempt` that may be negative.
fn from_attempt(len: usize, attempt: i64) -> usize {
    if attempt < 0 {
        (len as i64 + attempt).max(0) as usize
    } else {
        (attempt as usize).min(len)
    }
}

fn binary(tk: &Tokens, op: &str, attempt: i64) -> Option<Edits> {
    let mut ops: Vec<String> = vec![op.to_string()];
    ops.extend(siblings(op).iter().map(|s| s.to_string()));
    if op != "+=" {
        ops.push(format!("{op}="));
    }
    let mut places: Vec<usize> = ops.iter().flat_map(|o| binary_operators(tk, o)).collect();
    places.sort();
    let eqop = format!("{op}=");
    for &at in &places[from_attempt(places.len(), attempt)..] {
        let t = tk.at(at);
        if t == "+=" || t == "-=" || t == eqop {
            let right = atom_after(tk, at + 1);
            if right.is_some() && !tk.eq_at(at + 1, &["(", "s32", ")"]) {
                return Some(vec![(tk.starts[at + 1], "(s32)".into())]);
            }
            continue;
        }
        let (left, right) = (atom_before(tk, at), atom_after(tk, at + 1));
        let (Some(left), Some(_)) = (left, right) else { continue };
        let edits: Edits = [left, at + 1]
            .iter()
            .filter(|&&i| !tk.is_s32_at(i))
            .map(|&i| (tk.starts[i], "(s32)".to_string()))
            .collect();
        if !edits.is_empty() {
            return Some(edits);
        }
    }
    None
}

fn casts(tk: &Tokens, wanted: &dyn Fn(&[String]) -> bool) -> Vec<usize> {
    let mut out = vec![];
    for i in 0..tk.len() {
        if tk.at(i) != "(" {
            continue;
        }
        let Some(close) = matching(tk, i) else { continue };
        if close == i + 1 || close + 1 >= tk.len() {
            continue;
        }
        let inner = &tk.t[i + 1..close];
        if inner.iter().all(|t| t == "*" || is_name(t) || is_cast_word(t)) && wanted(inner) && !tk.is_s32_at(close + 1) {
            out.push(close + 1);
        }
    }
    out
}

fn word_cast(tk: &Tokens, attempt: usize, wanted: &dyn Fn(&[String]) -> bool) -> Option<Edits> {
    let places = casts(tk, wanted);
    (attempt < places.len()).then(|| vec![(tk.starts[places[attempt]], "(s32)".to_string())])
}

fn dereference(tk: &Tokens, attempt: usize, cast: &str) -> Option<Edits> {
    let places = unary_operators(tk, "*");
    if attempt >= places.len() || atom_after(tk, places[attempt] + 1).is_none() {
        return None;
    }
    Some(vec![(tk.starts[places[attempt] + 1], cast.to_string())])
}

fn complement(tk: &Tokens, attempt: usize) -> Option<Edits> {
    let places = unary_operators(tk, "~");
    if attempt >= places.len() || atom_after(tk, places[attempt] + 1).is_none() {
        return None;
    }
    Some(vec![(tk.starts[places[attempt] + 1], "(s32)".to_string())])
}

fn call_through_table(tk: &Tokens, attempt: usize) -> Option<Edits> {
    let mut places: Vec<(usize, usize, bool)> = vec![];
    for at in unary_operators(tk, "*") {
        if tk.eq_at(at + 1, &["("]) {
            let close = matching(tk, at + 1);
            let typed = close.is_some_and(|c| c > at + 2 && is_cast(tk, c));
            if typed {
                let c = close.unwrap();
                if tk.eq_at(c + 1, &["("]) {
                    if let Some(after) = matching(tk, c + 1) {
                        if tk.eq_at(after + 1, &["("]) {
                            places.push((at, after, true));
                        }
                    }
                }
                continue;
            }
            if let Some(c) = close {
                if tk.eq_at(c + 1, &["("]) {
                    places.push((at, c, false));
                }
            }
        }
    }
    if attempt >= places.len() {
        return None;
    }
    let (at, close, typed) = places[attempt];
    let mut edits = vec![(tk.starts[at], "((s32 (*)()) ".to_string()), (tk.ends[close], ")".to_string())];
    if !typed {
        edits.push((tk.starts[at + 1], "(s32 *)".to_string()));
    }
    Some(edits)
}

fn is_digit_char(c: char) -> bool {
    c.is_ascii_digit() || super::pattern_repairs::digit_value(c).is_some()
}

fn subscript(tk: &Tokens, attempt: usize) -> Option<Edits> {
    let mut places = vec![];
    for i in 0..tk.len() {
        if tk.at(i) != "[" {
            continue;
        }
        let Some(close) = matching(tk, i) else { continue };
        if close == i + 1 {
            continue;
        }
        let inner = &tk.t[i + 1..close];
        if tk.is_s32_at(i + 1) && inner.len() >= 3 || (inner.len() == 1 && inner[0].chars().next().is_some_and(is_digit_char)) {
            continue;
        }
        places.push((i + 1, close));
    }
    if attempt >= places.len() {
        return None;
    }
    let (start, close) = places[attempt];
    Some(vec![(tk.starts[start], "(s32)(".to_string()), (tk.starts[close], ")".to_string())])
}

/// The `*(` reads whose operand has no type, in the order the attempts take them.
fn untyped_places(tk: &Tokens) -> Vec<usize> {
    unary_operators(tk, "*").into_iter().filter(|&at| tk.eq_at(at + 1, &["("])).collect()
}

/// Whether the value read by the `*` at `at` is itself an address: `**(p + 8)`, `*(*(p + 8) + 4)`,
/// `M2C_FIELD(*(p + 8), T *, 4)`, `(*(p + 8))[i]` or `(*(p + 8))->m`. An address is a word, whatever the line assigns.
fn reads_address(tk: &Tokens, at: usize) -> bool {
    let Some(mut end) = matching(tk, at + 1) else { return false };
    let mut start = at;
    loop {
        // A cast of the value (`*(s8 *)(*(p + 8) + 4)`, the outer read typed first) changes nothing here.
        while start > 0 && tk.at(start - 1) == ")" && is_cast(tk, start - 1) {
            let Some(open) = matching(tk, start - 1) else { return false };
            start = open;
        }
        if start == 0 {
            return false;
        }
        let before = tk.at(start - 1);
        if before == "*" && !operand_end(tk, start - 1) && !in_type(tk, start - 1) {
            return true;
        }
        // The base after its scaled index: `(i * 4) + *(p + 8)`.
        if before == "+" && start > 1 && tk.at(start - 2) == ")" {
            let Some(index) = matching(tk, start - 2) else { return false };
            let scaled = (index + 1..start - 2).any(|i| tk.at(i) == "<<" || (tk.at(i) == "*" && operand_end(tk, i)));
            if scaled && index > 0 && tk.at(index - 1) == "(" {
                start = index;
                continue;
            }
        }
        if before != "(" {
            return false;
        }
        let open = start - 1;
        if open > 0 && tk.at(open - 1) == "M2C_FIELD" {
            return true;
        }
        let Some(close) = matching(tk, open) else { return false };
        // Alone in its parentheses, or the first term of a sum: a scaled or masked value is an index, not a base.
        let after = tk.at(end + 1);
        if (after != ")" && after != "+" && after != "-") || (open > 0 && is_name(tk.at(open - 1))) {
            return false;
        }
        if close + 1 < tk.len() && (tk.at(close + 1) == "->" || tk.at(close + 1) == "[") {
            return true;
        }
        (start, end) = (open, close);
    }
}

/// The type a local or parameter declared on its own line is read or written with: its scalar, a word for a pointer or
/// `M2C_UNK`.
fn local_type(source: &[char], name: &[char]) -> Option<String> {
    let name: String = escape(name).iter().collect();
    if let Some(d) = re_m(&format!(r"^[ \t]+({})[ \t]+{name}\b", SCALARS.join("|"))).search(source, 0) {
        return Some(group(source, &d, 1).iter().collect());
    }
    let word = format!(r"^[ \t]+(?:(?:struct[ \t]+)?\w+[ \t]*\*[ \t*]*|M2C_UNK(?:32)?[ \t]+){name}[ \t]*[;=]");
    re_m(&word).search(source, 0).map(|_| "s32".to_string())
}

/// The type an untyped read is given: a word when what it reads is an address (dereferenced again), else the type of
/// the local the line assigns or stores, else a byte. A pointer read as a byte compiles and is another program, and
/// every search after it starts from that program.
fn read_type(source: &[char], line_text: &[char], tk: &Tokens, attempt: usize) -> String {
    let at = untyped_places(tk).get(attempt).copied();
    if at.is_some_and(|at| reads_address(tk, at)) {
        return "s32".to_string();
    }
    let local = match re(r"\s*(\w+)\s*=[^=]").match_at(line_text, 0) {
        Some(m) => Some(group(line_text, &m, 1)),
        // `*(p + 8) = held;`: the store itself, at the start of the line
        None if at == Some(0) => re(r"[^=]=\s*([A-Za-z_]\w*)\s*;\s*$").search(line_text, 0).map(|m| group(line_text, &m, 1)),
        None => None,
    };
    local.and_then(|name| local_type(source, name)).unwrap_or_else(|| "u8".to_string())
}

fn untyped_read(tk: &Tokens, attempt: usize, kind: &str) -> Option<Edits> {
    let at = *untyped_places(tk).get(attempt)?;
    Some(vec![(tk.starts[at + 1], format!("({kind} *)"))])
}

fn float_conversion(tk: &Tokens, attempt: usize) -> Option<Edits> {
    let n = tk.len();
    let places: Vec<usize> = (0..n.saturating_sub(3))
        .filter(|&i| tk.at(i) == "(" && (tk.at(i + 1) == "f32" || tk.at(i + 1) == "f64") && tk.at(i + 2) == ")" && atom_after(tk, i + 3).is_some())
        .collect();
    if attempt >= places.len() {
        return None;
    }
    Some(vec![(tk.starts[places[attempt] + 3], "(s32)".to_string())])
}

fn split_arguments(tk: &Tokens, open_at: usize) -> Vec<usize> {
    let Some(close) = matching(tk, open_at) else { return vec![] };
    let mut starts = vec![open_at + 1];
    let mut depth = 0i64;
    for i in open_at + 1..close {
        let t = tk.at(i);
        if is_open(t) {
            depth += 1;
        } else if is_close(t) {
            depth -= 1;
        } else if t == "," && depth == 0 {
            starts.push(i + 1);
        }
    }
    starts
}

fn py_strip_str(t: &[char]) -> Text {
    strip(t).to_vec()
}

fn convert_argument(source: &[char], text: &[char], name: &[char], number: i128) -> Option<Edits> {
    let pat = format!(
        r"^[A-Za-z_][^\n;()=]*\b{}\(([^()\n]*)\)[ \t]*\{{",
        escape(name).iter().collect::<String>()
    );
    let d = re_m(&pat).search(source, 0)?;
    let params_text = group(source, &d, 1);
    let params: Vec<Text> = params_text.split(|&c| c == ',').map(py_strip_str).collect();
    if !(1 <= number && number <= params.len() as i128) {
        return None;
    }
    let param = &params[number as usize - 1];
    if param.is_empty() || *param == cs("void") {
        return None;
    }
    let kind: Text = match re(r"\b[A-Za-z_]\w*$").search(param, 0) {
        Some(m) => {
            let mut k = param[..m[0].unwrap()].to_vec();
            k.extend_from_slice(&param[m[1].unwrap()..]);
            py_strip_str(&k)
        }
        None => py_strip_str(param),
    };
    if kind.is_empty() {
        return None;
    }
    let tk = Tokens::new(text);
    let name_s: String = name.iter().collect();
    for i in 0..tk.len().saturating_sub(1) {
        if tk.at(i) == name_s && tk.at(i + 1) == "(" && (i == 0 || (tk.at(i - 1) != "." && tk.at(i - 1) != "->")) {
            let starts = split_arguments(&tk, i + 1);
            if number as usize <= starts.len() {
                let k: String = kind.iter().collect();
                let mut convert = format!("({k})");
                if kind.last() == Some(&'*') {
                    convert.push_str("(s32)");
                }
                return Some(vec![(tk.starts[starts[number as usize - 1]], convert)]);
            }
        }
    }
    None
}

fn drop_parameters(source: &[char], name: &[char]) -> Option<Text> {
    let pat = format!(
        r"^([A-Za-z_][^\n;()=]*\b{})\(([^()\n]+)\);",
        escape(name).iter().collect::<String>()
    );
    let f = re_m(&pat).search(source, 0)?;
    if strip(group(source, &f, 2)) == cs("void").as_slice() {
        return None;
    }
    let mut out = source[..f[0].unwrap()].to_vec();
    out.extend_from_slice(group(source, &f, 1));
    out.extend(cs("();"));
    out.extend_from_slice(&source[f[1].unwrap()..]);
    Some(out)
}

/// `compact(source)`: without comments, indentation and trailing blanks; `None` when that changes nothing.
pub fn compact(source: &[char]) -> Option<Text> {
    use super::csource::sub;
    let out = sub(&re(r"[ \t]*/\*.*?\*/"), source, &[]);
    let out = sub(&re_m(r"^[ \t]+"), &out, &[]);
    let out = sub(&re_m(r"[ \t]+$"), &out, &[]);
    let out = sub(&re(r"\n{3,}"), &out, &['\n', '\n']);
    (out != source).then_some(out)
}

fn ido_message(text: &[char]) -> Option<String> {
    let s: String = text.iter().collect();
    let sw = |p: &str| s.starts_with(p);
    if sw("Unacceptable operand of == or !=") {
        return Some("invalid operands to binary ==".into());
    }
    if sw("Bad operand type for += or -=") {
        return Some("invalid operands to binary +=".into());
    }
    if sw("Cast a pointer into a non-integral type") {
        return Some("ido: pointer cast to a float".into());
    }
    if sw("Cast a non-integral type into a pointer") {
        return Some("ido: float cast to a pointer".into());
    }
    if sw("Dereferenced a non-pointer") {
        return Some("invalid type argument of `unary *'".into());
    }
    if sw("The number of arguments doesn't agree") {
        return Some("too few arguments to function".into());
    }
    if sw("Should only subscript an array with an integral expression") {
        return Some("array subscript is not an integer".into());
    }
    if sw("Non-function name referenced in function call") {
        return Some("called object is not a function".into());
    }
    for (words, operator) in [("a multiplicative operator", "*"), ("an additive operator", "+"), ("a shift operator", "<<"), ("relational operator", "<")] {
        if sw(&format!("Unacceptable operand of {words}")) {
            return Some(format!("invalid operands to binary {operator}"));
        }
    }
    if let Some(m) = re_ido_operand().match_at(text, 0) {
        return Some(format!("invalid operands to binary {}", group(text, &m, 1).iter().collect::<String>()));
    }
    None
}

/// `diagnostics(log)`: `(line, message)` of each error reported, once per line and message. `None`: a line number
/// Python cannot read as an int (handed back).
pub fn diagnostics(log: &[char]) -> Option<Vec<(i128, String)>> {
    let mut seen: Vec<(String, String)> = vec![];
    let mut out = vec![];
    for raw in splitlines(log) {
        let text = strip(raw);
        let (line, message): (String, String);
        if let Some(f) = re_diag().match_at(text, 0).filter(|m| m[1].is_some()) {
            let m3: String = group(text, &f, 3).iter().collect();
            if m3.contains("warning") {
                continue;
            }
            let kind: String = group(text, &f, 1).iter().collect();
            line = if kind == "c" { group(text, &f, 2).iter().collect() } else { "0".into() };
            message = m3;
        } else if let Some(i) = re_ido().match_at(text, 0) {
            line = group(text, &i, 1).iter().collect();
            match ido_message(group(text, &i, 2)) {
                Some(m) => message = m,
                None => continue,
            }
        } else {
            continue;
        }
        let key = (line.clone(), message.clone());
        if !seen.contains(&key) {
            seen.push(key);
            out.push((py_int(&cs(&line), 10)?, message));
        }
    }
    Some(out)
}

fn apply(text: &[char], mut edits: Edits) -> Text {
    edits.sort_by(|a, b| b.cmp(a));
    let mut t = text.to_vec();
    for (pos, ins) in edits {
        let p = pos.min(t.len());
        let tail = t.split_off(p);
        t.extend(ins.chars());
        t.extend(tail);
    }
    t
}

fn join(lines: &[Text]) -> Text {
    let mut out = vec![];
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.extend_from_slice(l);
    }
    out
}

fn split_nl(t: &[char]) -> Vec<Text> {
    t.split(|&c| c == '\n').map(|x| x.to_vec()).collect()
}

fn replace_line(lines: &[Text], line: usize, text: Text) -> Text {
    let mut v: Vec<Text> = lines.to_vec();
    v[line - 1] = text;
    join(&v)
}

fn lstrip_starts(t: &[char], prefixes: &[&str]) -> bool {
    let mut a = 0;
    while a < t.len() && py_isspace(t[a]) {
        a += 1;
    }
    prefixes.iter().any(|p| t[a..].starts_with(&cs(p)))
}

/// `repair(source, line, message, attempt=0)`: `source` with line `line` (1-based) changed for the compiler's `message`,
/// `None` when nothing fits. `Err(())` (a negative `attempt`, or a number Python parses differently): handed back.
pub fn repair(source: &[char], line: i128, message: &[char], attempt: i64) -> Result<Option<Text>, ()> {
    if attempt < 0 {
        return Err(());
    }
    if line == 0 {
        let lines = split_nl(source);
        for at in 1..=lines.len() {
            if lstrip_starts(&lines[at - 1], &["#", "/*", "//"]) {
                continue;
            }
            if let Some(changed) = repair(source, at as i128, message, 0)? {
                if changed != source {
                    return Ok(Some(changed));
                }
            }
        }
        return Ok(None);
    }
    let msg: String = message.iter().collect();
    if let Some(f) = re(r"incompatible type for argument (\d+) of `(\w+)'").search(message, 0) {
        if attempt != 0 {
            return Ok(None);
        }
        let name = group(message, &f, 2).to_vec();
        if let Some(dropped) = drop_parameters(source, &name) {
            return Ok(Some(dropped));
        }
        let lines = split_nl(source);
        if !(1 <= line && line <= lines.len() as i128) {
            return Ok(None);
        }
        let number = py_int(group(message, &f, 1), 10).ok_or(())?;
        let l = line as usize;
        let Some(edits) = convert_argument(source, &lines[l - 1], &name, number) else { return Ok(None) };
        if edits.is_empty() {
            return Ok(None);
        }
        let text = apply(&lines[l - 1], edits);
        return Ok(Some(replace_line(&lines, l, text)));
    }
    if let Some(f) = re(r"(?:too few|too many) arguments to function(?: `(\w+)')?").search(message, 0) {
        let lines = split_nl(source);
        if !(1 <= line && line <= lines.len() as i128) {
            return Ok(None);
        }
        let l = line as usize;
        let ltext = &lines[l - 1];
        let mut names: Vec<Text> = vec![];
        if f[2].is_some() {
            names.push(group(message, &f, 1).to_vec());
        } else {
            for m in re(r"\b([A-Za-z_]\w*)\s*\(").find_all(ltext) {
                names.push(group(ltext, &m, 1).to_vec());
            }
        }
        let mut uniq: Vec<Text> = vec![];
        for n in names {
            if !uniq.contains(&n) {
                uniq.push(n);
            }
        }
        let mut changed: Vec<Text> = vec![];
        for n in &uniq {
            if let Some(d) = drop_parameters(source, n) {
                changed.push(d);
            }
        }
        for p in re(r"\(\*+\)\([^()]+\)").find_all(ltext) {
            let (ps, pe) = (p[0].unwrap(), p[1].unwrap());
            let ptext = &ltext[ps..pe];
            let mut trimmed = ptext.to_vec();
            while trimmed.last() == Some(&')') {
                trimmed.pop();
            }
            let last = trimmed.split(|&c| c == '(').last().unwrap_or(&[]);
            if strip(last) != cs("void").as_slice() {
                let tail = re(r"\)\([^()]+\)$").search(ptext, 0);
                let mut rebuilt = ptext.to_vec();
                if let Some(t) = tail {
                    rebuilt = ptext[..t[0].unwrap()].to_vec();
                    rebuilt.extend(cs(")()"));
                    rebuilt.extend_from_slice(&ptext[t[1].unwrap()..]);
                }
                let mut text = ltext[..ps].to_vec();
                text.extend(rebuilt);
                text.extend_from_slice(&ltext[pe..]);
                changed.push(replace_line(&lines, l, text));
            }
        }
        if changed.is_empty() {
            for n in &uniq {
                let ns: String = n.iter().collect();
                let call_in = format!("{ns}(");
                let marker = format!("((s32 (*)()){ns})");
                if super::pattern_repairs::contains(ltext, &call_in) && !super::pattern_repairs::contains(ltext, &marker) {
                    let pat = format!(r"(?<![\w.>]){}\(", escape(n).iter().collect::<String>());
                    let call = match re(&pat).search(ltext, 0) {
                        Some(m) => {
                            let mut c = ltext[..m[0].unwrap()].to_vec();
                            c.extend(cs(&format!("((s32 (*)()){ns})(")));
                            c.extend_from_slice(&ltext[m[1].unwrap()..]);
                            c
                        }
                        None => ltext.clone(),
                    };
                    changed.push(replace_line(&lines, l, call));
                }
            }
        }
        return Ok(changed.get(attempt as usize).cloned());
    }
    let lines = split_nl(source);
    if !(1 <= line && line <= lines.len() as i128) {
        return Ok(None);
    }
    let l = line as usize;
    let text = &lines[l - 1];
    let code: &[char] = match super::pattern_repairs::find_text(text, &cs("/*"), 0) {
        Some(c) => &text[..c],
        None => text,
    };
    let tk = Tokens::new(code);
    let a = attempt as usize;
    let edits: Option<Edits>;
    if let Some(f) = re_binary().search(message, 0) {
        let op: String = group(message, &f, 1).iter().collect();
        edits = binary(&tk, &op, attempt);
    } else if msg == "ido: pointer cast to a float" {
        edits = word_cast(&tk, a, &|inner| inner.last().is_some_and(|t| t == "f32" || t == "f64"));
    } else if msg == "ido: float cast to a pointer" {
        let mut e = word_cast(&tk, a, &|inner| inner.last().is_some_and(|t| t == "*"));
        if e.is_none() {
            let bases: Vec<usize> = re(r"M2C_FIELD\((?!\(s32\))").find_all(code).iter().map(|m| m[1].unwrap()).collect();
            let spent = casts(&tk, &|inner| inner.last().is_some_and(|t| t == "*")).len();
            if a >= spent && a - spent < bases.len() {
                e = Some(vec![(bases[a - spent], "(s32)".to_string())]);
            }
        }
        edits = e;
    } else if msg.contains("arithmetic on pointer to an incomplete type") {
        edits = binary(&tk, "+", attempt).or_else(|| binary(&tk, "-", attempt - binary_operators(&tk, "+").len() as i64));
    } else if msg.contains("array subscript is not an integer") {
        edits = subscript(&tk, a);
    } else if msg.contains("void value not ignored") || msg.contains("invalid use of void expression") {
        edits = untyped_read(&tk, a, &read_type(source, code, &tk, a));
    } else if msg.contains("pointer value used where a floating point value was expected") {
        edits = float_conversion(&tk, a);
    } else if msg.contains("invalid type argument of `unary *") {
        edits = dereference(&tk, a, "(s32 *)");
    } else if msg.contains("wrong type argument to bit-complement") {
        edits = complement(&tk, a);
    } else if msg.contains("called object is not a function") {
        edits = call_through_table(&tk, a);
    } else {
        return Ok(None);
    }
    let Some(edits) = edits else { return Ok(None) };
    if edits.is_empty() {
        return Ok(None);
    }
    let new_text = apply(text, edits);
    Ok(Some(replace_line(&lines, l, new_text)))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let ffi = a.iter().any(|s| s.starts_with("u:") || s.contains("[u:") || s.contains(",u:"));
    let _ = ffi;
    match name {
        "compile_error_repairs.diagnostics" => {
            if a.len() != 1 || a[0] == "none" {
                return Some("ni".into());
            }
            Some(diagnostics(&text(a[0])).map_or("ni".into(), |v| list(&v, |(l, m)| tuple(&[l.to_string(), s(&cs(m))]))))
        }
        "compile_error_repairs.compact" => {
            if a.len() != 1 || a[0] == "none" {
                return Some("ni".into());
            }
            Some(opt(compact(&text(a[0])), |t| s(&t)))
        }
        "compile_error_repairs.repair" => {
            if !(3..=4).contains(&a.len()) || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let attempt = if a.len() == 4 { int(a[3]) as i64 } else { 0 };
            Some(match repair(&text(a[0]), int(a[1]) as i128, &text(a[2]), attempt) {
                Ok(v) => opt(v, |t| s(&t)),
                Err(()) => "ni".into(),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VOID: &str = "void value not ignored as it ought to be";

    /// Line 5 of a function with one local of each kind, after a repair of the diagnostic `VOID`.
    fn fixed(statement: &str, attempt: i64) -> String {
        let src = format!("s32 f(void *p) {{\n    s8 small;\n    void *held;\n    M2C_UNK raw;\n    {statement}\n}}\n");
        let out = repair(&cs(&src), 5, &cs(VOID), attempt).unwrap().expect("a repair");
        out.iter().collect::<String>().lines().nth(4).unwrap().trim().to_string()
    }

    #[test]
    fn a_read_that_is_dereferenced_again_is_a_word() {
        assert_eq!(fixed("raw = **(p + (i * 4));", 0), "raw = **(s32 *)(p + (i * 4));");
        assert_eq!(fixed("small = ***(p + 8);", 0), "small = ***(s32 *)(p + 8);");
        assert_eq!(fixed("small = *(*(p + 8) + 4);", 1), "small = *(*(s32 *)(p + 8) + 4);");
        assert_eq!(fixed("small = *(s8 *)(*(p + 8) + 4);", 1), "small = *(s8 *)(*(s32 *)(p + 8) + 4);");
        assert_eq!(fixed("M2C_FIELD(*(p + 8), s8 *, 0x20) = 1;", 0), "M2C_FIELD(*(s32 *)(p + 8), s8 *, 0x20) = 1;");
        assert_eq!(fixed("small = M2C_FIELD(**(p + 8), s8 *, 4);", 0), "small = M2C_FIELD(**(s32 *)(p + 8), s8 *, 4);");
        assert_eq!(fixed("M2C_FIELD(((i * 4) + *(p + 8)), s8 *, 4) = 1;", 0), "M2C_FIELD(((i * 4) + *(s32 *)(p + 8)), s8 *, 4) = 1;");
        assert_eq!(fixed("small = (*(p + 8))[2];", 0), "small = (*(s32 *)(p + 8))[2];");
    }

    #[test]
    fn a_read_kept_in_a_pointer_or_untyped_local_is_a_word() {
        assert_eq!(fixed("held = *(p + 8);", 0), "held = *(s32 *)(p + 8);");
        assert_eq!(fixed("raw = *(p + 8);", 0), "raw = *(s32 *)(p + 8);");
    }

    #[test]
    fn a_store_takes_the_type_of_the_local_it_stores() {
        assert_eq!(fixed("*(p + 8) = held;", 0), "*(s32 *)(p + 8) = held;");
        assert_eq!(fixed("*(p + 8) = small;", 0), "*(s8 *)(p + 8) = small;");
        assert_eq!(fixed("*(p + 8) = 1;", 0), "*(u8 *)(p + 8) = 1;");
    }

    #[test]
    fn a_plain_read_keeps_the_width_of_its_local() {
        assert_eq!(fixed("small = *(p + 8);", 0), "small = *(s8 *)(p + 8);");
        assert_eq!(fixed("g(*(p + 8));", 0), "g(*(u8 *)(p + 8));");
        assert_eq!(fixed("small = *(*(p + 8) * 4 + p);", 1), "small = *(*(s8 *)(p + 8) * 4 + p);");
    }
}
