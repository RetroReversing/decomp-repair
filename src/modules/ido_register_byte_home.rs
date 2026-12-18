//! Rust-only repair: IDO `-O1` gives every declared local a frame home of its declared width, `register` locals
//! included, in declaration order (the first declared highest). Byte values kept in word `register` locals, unused
//! word `register` locals that only hold a saved register number, and a register pointer declared above the stack
//! locals the target lays out first make the frame larger than the target's.
//!
//! A 299-instruction N64 display-list function (IDO 5.3 `-O1 -mips1 -G 0`) stayed at 82 after every search: every
//! instruction right but the frame `-0x88` against the target's `-0x78`, so every stack offset was 0x10 off. Its saved
//! best declared `register s32` for a byte field it read (`t = p->field_21;`), for an alpha value
//! (`a = D_8011FC52;`, `a = p->field_1C;`, `a = ((u32)(x * y) >> 8) & 0xFF;`), for three unused registers that keep
//! `$s2..$s4` free (the target saves only `$s0, $s1, $s5..$s7`), then the list cursor and a record pointer, all above the
//! macros' `Gfx *` stack locals, plus a phantom `s32 mode;` holding the target's one unused frame word (0x5C).
//! Measured with the exact judge (one function; probes of small functions agree): a home follows the declared width,
//! so three unused `register s32` locals cost 12 bytes and three `register u8` ones pack into one word; an unused
//! `register` local declared in a block keeps its home and its register; the home of a local declared between two
//! stack locals sits between their slots. Two edits, each worse alone (82 -> 115, 82 -> 115), together 82 -> 65 with
//! the frame and every slot right:
//! - **byte register locals** (`ido_register_byte_home_narrow`): each word `register` local that is never named, or
//!   whose every assignment stores a byte (a `u8` variable or parameter, an `unsigned char` member, a literal up to 255,
//!   a `(u8)` cast, or a value masked with `& 0xFF`), declared `u8`, its masks dropped (a `register u8` store truncates
//!   itself: `mflo; srl; move; andi; move` as the target);
//! - **the register home moved** (`ido_register_home_slot`): a `register` declaration moved below later stack locals
//!   (into an unused local's place, or after a stack declaration), keeping the order of the `register` declarations,
//!   which decides their saved registers. Its home then takes the slot the target leaves between those locals.
//! `ido_register_byte_home` offers both as one child. Every child computes the same values: a byte stored in a `u8`
//! local is the same byte, and `x & 0xFF` stored in a `u8` is `x` stored there; a declaration moved within the function's
//! top declarations does not change what any statement means (docs/learnings/function/ido-display-list-register-byte-homes.md).
use super::csource::blank;
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
type Edit = (usize, usize, String);
const MODULE: &str = "ido_register_byte_home";
const NARROW: &str = "ido_register_byte_home_narrow";
const SLOT: &str = "ido_register_home_slot";
/// Moves offered per `register` declaration (the target positions after it, nearest first).
const MOST_MOVES: usize = 6;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: MODULE,
    families: &[MODULE, NARROW, SLOT],
    needs: &["source", "name", "header"],
    order: 142,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const WORD: [&str; 7] = ["s32", "int", "u32", "unsigned", "unsigned int", "signed int", "long"];
const BYTE: [&str; 2] = ["u8", "unsigned char"];

fn is_word_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn ident(t: &str) -> bool {
    !t.is_empty() && !t.as_bytes()[0].is_ascii_digit() && t.bytes().all(is_word_char)
}

/// One line of the function's top declarations: `[register] TYPE NAME[, NAME...];`.
struct Decl {
    line: (usize, usize),
    register: bool,
    kind: String,
    type_span: (usize, usize),
    names: Vec<String>,
}

/// The declarations at the top of the body, up to the first line that is not one, and where the statements start.
fn declarations(clean: &str, opening: usize, end: usize) -> (Vec<Decl>, usize) {
    let mut out = vec![];
    let mut at = opening + 1;
    let mut body = at;
    while at < end {
        let line_end = clean[at..end].find('\n').map_or(end, |p| at + p);
        let line = &clean[at..line_end];
        let trimmed = line.trim();
        if trimmed.is_empty() {
            at = line_end + 1;
            body = at.min(end);
            continue;
        }
        let Some(decl) = trimmed.strip_suffix(';') else { break };
        if decl.contains(['=', '(', ')', '{', '}', '[', ';']) {
            break;
        }
        let words: Vec<&str> = decl.split_whitespace().collect();
        if words.is_empty() || ["return", "goto", "break", "continue"].contains(&words[0]) {
            break;
        }
        let register = words[0] == "register";
        let skip = usize::from(register);
        // The type is the leading identifier words; the declarators follow, split by commas.
        let mut parts = decl.splitn(2, ',');
        let first = parts.next().unwrap_or("");
        let rest = parts.next();
        let first_words: Vec<&str> = first.split_whitespace().collect();
        if first_words.len() < skip + 2 {
            break;
        }
        let last = first_words[first_words.len() - 1];
        let kind_words = &first_words[skip..first_words.len() - 1];
        if !kind_words.iter().all(|w| ident(w)) {
            break;
        }
        let mut names = vec![last.trim_start_matches('*').to_string()];
        let mut kind = kind_words.join(" ");
        if last.starts_with('*') {
            kind.push_str(" *");
        }
        if let Some(rest) = rest {
            for d in rest.split(',') {
                names.push(d.trim().trim_start_matches('*').trim().to_string());
            }
        }
        if !names.iter().all(|n| ident(n)) {
            break;
        }
        let indent = line.len() - line.trim_start().len();
        let mut type_start = at + indent;
        if register {
            type_start += "register".len();
            type_start += clean[type_start..].len() - clean[type_start..].trim_start().len();
        }
        let type_end = type_start + kind_words.join(" ").len();
        out.push(Decl { line: (at, (line_end + 1).min(end)), register, kind, type_span: (type_start, type_end), names });
        at = line_end + 1;
        body = at.min(end);
    }
    (out, body)
}

/// Word-boundary occurrences of `name` in `text[from..to]`.
fn occurrences(text: &str, name: &str, from: usize, to: usize) -> Vec<usize> {
    let bytes = text.as_bytes();
    let mut out = vec![];
    let mut at = from;
    while let Some(p) = text[at..to].find(name) {
        let i = at + p;
        let j = i + name.len();
        let before = i > 0 && is_word_char(bytes[i - 1]);
        let after = j < bytes.len() && is_word_char(bytes[j]);
        if !before && !after {
            out.push(i);
        }
        at = j;
    }
    out
}

fn prev_char(text: &str, at: usize) -> (Option<u8>, usize) {
    let bytes = text.as_bytes();
    let mut i = at;
    while i > 0 {
        i -= 1;
        if !bytes[i].is_ascii_whitespace() {
            return (Some(bytes[i]), i);
        }
    }
    (None, 0)
}

fn next_non_space(text: &str, at: usize) -> usize {
    let bytes = text.as_bytes();
    let mut i = at;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

/// The end of the expression starting at `at`: the `;` at bracket depth 0.
fn statement_end(text: &str, at: usize, end: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (k, c) in text[at..end].bytes().enumerate() {
        match c {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            b';' if depth == 0 => return Some(at + k),
            _ => {}
        }
    }
    None
}

/// `(e)` with its brackets matching around the whole text.
fn strip_parens(t: &str) -> &str {
    let mut t = t.trim();
    loop {
        if !(t.starts_with('(') && t.ends_with(')')) {
            return t;
        }
        let mut depth = 0i32;
        let mut whole = true;
        for (k, c) in t.bytes().enumerate() {
            match c {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 && k + 1 < t.len() {
                        whole = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if !whole {
            return t;
        }
        t = t[1..t.len() - 1].trim();
    }
}

/// Depth-0 positions of operator characters other than member access.
fn top_operators(t: &str) -> Vec<(usize, u8)> {
    let bytes = t.as_bytes();
    let mut out = vec![];
    let mut depth = 0i32;
    for (k, &c) in bytes.iter().enumerate() {
        match c {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            _ if depth == 0 && b"+-*/%&|^<>?:=!~,".contains(&c) => {
                let arrow = c == b'-' && bytes.get(k + 1) == Some(&b'>');
                let arrow_end = c == b'>' && k > 0 && bytes[k - 1] == b'-';
                if !arrow && !arrow_end {
                    out.push((k, c));
                }
            }
            _ => {}
        }
    }
    out
}

fn literal_byte(t: &str) -> bool {
    let t = t.trim().trim_end_matches(['u', 'U']);
    let value = if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(h, 16).ok()
    } else if !t.is_empty() && t.bytes().all(|c| c.is_ascii_digit()) {
        t.parse().ok()
    } else {
        None
    };
    value.is_some_and(|v| v <= 0xFF)
}

/// `NAME` declared as a byte somewhere in `context` (a variable, parameter or struct member): `u8 NAME` or
/// `unsigned char NAME` followed by `;`, `,` or `)`.
fn declared_byte(context: &str, name: &str) -> bool {
    for i in occurrences(context, name, 0, context.len()) {
        let after = next_non_space(context, i + name.len());
        if !matches!(context.as_bytes().get(after), Some(b';' | b',' | b')')) {
            continue;
        }
        let head = context[..i].trim_end();
        if BYTE.iter().any(|b| head.ends_with(b) && head[..head.len() - b.len()].ends_with(|c: char| !is_word_char(c as u8)))
        {
            return true;
        }
    }
    false
}

/// What a byte store of `rhs` writes: `Some(None)` keeps it, `Some(Some(e))` replaces it with `e` (its `& 0xFF` dropped),
/// `None` when the value may not be a byte.
fn byte_value(rhs: &str, context: &str) -> Option<Option<String>> {
    let inner = strip_parens(rhs);
    if literal_byte(inner) {
        return Some(None);
    }
    if ident(inner) {
        return declared_byte(context, inner).then_some(None);
    }
    for cast in ["(u8)", "(unsigned char)"] {
        if let Some(rest) = inner.strip_prefix(cast) {
            if top_operators(rest).is_empty() {
                return Some(None);
            }
        }
    }
    let ops = top_operators(inner);
    if ops.is_empty() {
        // A member access `...->FIELD` / `....FIELD` of an `unsigned char` member.
        let field_start = inner.rfind(|c: char| !is_word_char(c as u8)).map_or(0, |p| p + 1);
        let field = &inner[field_start..];
        let head = inner[..field_start].trim_end();
        if ident(field) && (head.ends_with("->") || head.ends_with('.')) && declared_byte(context, field) {
            return Some(None);
        }
        return None;
    }
    // `E & 0xFF`: the last `&` at depth 0, with no operator of lower precedence beside it.
    if ops.iter().any(|&(_, c)| b"|^?:=,".contains(&c)) {
        return None;
    }
    let bytes = inner.as_bytes();
    let amps: Vec<usize> = ops
        .iter()
        .filter(|&&(k, c)| c == b'&' && bytes.get(k + 1) != Some(&b'&') && (k == 0 || bytes[k - 1] != b'&'))
        .map(|&(k, _)| k)
        .collect();
    let logical = ops.iter().any(|&(k, c)| c == b'&' && bytes.get(k + 1) == Some(&b'&'));
    let &last = amps.last()?;
    if logical || !matches!(inner[last + 1..].trim(), "0xFF" | "0xff" | "0XFF" | "255") {
        return None;
    }
    let left = inner[..last].trim();
    (!left.is_empty()).then(|| Some(left.to_string()))
}

/// The edits that make one word `register` local a `u8`: its type and its masks; `None` when it may hold more.
fn narrow_one(clean: &str, decl: &Decl, body: usize, end: usize, context: &str) -> Option<Vec<Edit>> {
    if !decl.register || decl.names.len() != 1 || !WORD.contains(&decl.kind.as_str()) {
        return None;
    }
    let name = &decl.names[0];
    let mut edits = vec![(decl.type_span.0, decl.type_span.1, "u8".to_string())];
    let bytes = clean.as_bytes();
    for at in occurrences(clean, name, body, end) {
        let (before, b) = prev_char(clean, at);
        if before == Some(b'&') && !(b > 0 && bytes[b - 1] == b'&') {
            let (ahead, _) = prev_char(clean, b);
            // `x & name` is a binary and; after `)` it may be a cast's operand (`(s32)&name`), so decline then too.
            if !ahead.is_some_and(|c| is_word_char(c) || c == b']') {
                return None; // address taken
            }
        }
        if matches!(before, Some(b'+' | b'-')) && b > 0 && bytes[b - 1] == before.unwrap() {
            return None;
        }
        let after = next_non_space(clean, at + name.len());
        let rest = &clean[after..end];
        if rest.starts_with("++") || rest.starts_with("--") {
            return None;
        }
        let compound = ["+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>="];
        if compound.iter().any(|op| rest.starts_with(op)) {
            return None;
        }
        if rest.starts_with('=') && !rest.starts_with("==") {
            let statement_start = matches!(before, Some(b';' | b'{' | b'}' | b')'))
                || (before == Some(b'e') && clean[..=b].ends_with("else"));
            if !statement_start {
                return None;
            }
            let value = after + 1;
            let stop = statement_end(clean, value, end)?;
            match byte_value(&clean[value..stop], context)? {
                None => {}
                Some(e) => edits.push((value, stop, format!(" {e}"))),
            }
        }
    }
    Some(edits)
}

fn apply(src: &str, edits: &[Edit]) -> Option<String> {
    let mut sorted = edits.to_vec();
    sorted.sort_by_key(|e| e.0);
    if sorted.windows(2).any(|w| w[0].1 > w[1].0) {
        return None;
    }
    let mut out = src.to_string();
    for (start, stop, text) in sorted.iter().rev() {
        out.replace_range(*start..*stop, text);
    }
    Some(out)
}

struct Part {
    src: String,
    clean: String,
    decls: Vec<Decl>,
    body: usize,
    end: usize,
}

fn part(source: &str, name: &[char]) -> Option<Part> {
    let chars = cs(source);
    let found = view(&chars, name)?;
    if !source.is_ascii() {
        return None;
    }
    let clean: String = blank(&chars).iter().collect();
    let (opening, end) = (found.opening, found.end);
    if source[opening..end] != clean[opening..end] {
        return None;
    }
    let (decls, body) = declarations(&clean, opening, end);
    Some(Part { src: source.to_string(), clean, decls, body, end })
}

/// Every word `register` local that holds only bytes, made `u8` together.
fn narrowed(p: &Part, header: &str) -> Option<String> {
    let context = format!("{}\n{}", blank(&cs(header)).iter().collect::<String>(), p.clean);
    let mut edits = vec![];
    for decl in &p.decls {
        if let Some(e) = narrow_one(&p.clean, decl, p.body, p.end, &context) {
            edits.extend(e);
        }
    }
    if edits.is_empty() {
        return None;
    }
    apply(&p.src, &edits)
}

/// Each `register` declaration moved below the stack declarations that follow it (into an unused one's place, or after
/// one), never past another `register` declaration.
fn moved(p: &Part) -> Vec<String> {
    let mut out = vec![];
    for (i, r) in p.decls.iter().enumerate() {
        if !r.register || r.names.len() != 1 {
            continue;
        }
        let text = &p.src[r.line.0..r.line.1];
        let mut moves = 0;
        for u in &p.decls[i + 1..] {
            if u.register || moves >= MOST_MOVES {
                break;
            }
            let unused =
                u.names.len() == 1 && occurrences(&p.clean, &u.names[0], p.decls[0].line.0, p.end).len() == 1;
            let edits = if unused {
                vec![(r.line.0, r.line.1, String::new()), (u.line.0, u.line.1, text.to_string())]
            } else {
                vec![(r.line.0, r.line.1, String::new()), (u.line.1, u.line.1, text.to_string())]
            };
            if let Some(child) = apply(&p.src, &edits) {
                out.push(child);
                moves += 1;
            }
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let src: String = source.iter().collect();
    if !src.contains("register") {
        return vec![];
    }
    let Some(p) = part(&src, name) else { return vec![] };
    let header: String = header.iter().collect();
    let mut out: Vec<(Text, Text)> = vec![];
    let push = |family: &str, child: String, out: &mut Vec<(Text, Text)>| {
        let child = cs(&child);
        if child != source && !out.iter().any(|(_, c)| *c == child) {
            out.push((cs(family), child));
        }
    };
    let narrow = narrowed(&p, &header);
    if let Some(n) = &narrow {
        push(NARROW, n.clone(), &mut out);
        if let Some(np) = part(n, name) {
            for child in moved(&np) {
                push(MODULE, child, &mut out);
            }
        }
    }
    for child in moved(&p) {
        push(SLOT, child, &mut out);
    }
    out
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if method != "ido_register_byte_home.variants" {
        return None;
    }
    let [source, name, header] = args else { return None };
    Some(list(&variants(&text(source), &text(name), &text(header)), |(family, child)| tuple(&[s(family), s(child)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "extern u8 D_8011FC52;
extern u8 *D_800E20C0;
extern u8 D_8011FC18[];
typedef struct { unsigned char pad_0[1]; unsigned char field_1; unsigned char field_1C; unsigned char field_21; } Rec;
void g(s32);

void f(u8 *arg0) {
    register s32 temp_s0;
    register s32 var_s1;
    register s32 pad_s2;
    register s32 pad_s3;
    register u8 *dl;
    register u8 *st;
    u8 *sp68, *sp64;
    s32 mode;
    u8 *sp58;

    temp_s0 = ((Rec*)arg0)->field_21;
    if (((Rec*)arg0)->field_1C == 0xFF) {
        var_s1 = D_8011FC52;
    } else {
        var_s1 = ((u32)(((Rec*)arg0)->field_1C * D_8011FC52) >> 8) & 0xFF;
    }
    g(temp_s0 + var_s1);
    dl = D_800E20C0;
    sp68 = dl;
    dl += 8;
    sp64 = dl;
    dl += 8;
    st = D_8011FC18;
    sp58 = st;
    D_800E20C0 = dl;
}
";

    fn run(source: &str) -> Vec<(String, String)> {
        variants(&cs(source), &cs("f"), &cs(""))
            .into_iter()
            .map(|(f, c)| (f.iter().collect(), c.iter().collect()))
            .collect()
    }

    #[test]
    fn narrows_byte_and_unused_register_locals_and_moves_the_pointer_home() {
        let out = run(SOURCE);
        let narrow = &out.iter().find(|(f, _)| f == NARROW).expect("narrow child").1;
        assert!(narrow.contains("register u8 temp_s0;"));
        assert!(narrow.contains("register u8 var_s1;"));
        assert!(narrow.contains("register u8 pad_s2;"));
        assert!(narrow.contains("register u8 pad_s3;"));
        assert!(narrow.contains("register u8 *dl;"), "pointers keep their type");
        assert!(narrow.contains("var_s1 = ((u32)(((Rec*)arg0)->field_1C * D_8011FC52) >> 8);"), "{narrow}");
        // The combination: the record pointer's declaration takes the unused `mode` local's place.
        let both = out
            .iter()
            .find(|(f, c)| f == MODULE && c.contains("u8 *sp68, *sp64;\n    register u8 *st;\n    u8 *sp58;"))
            .expect("combined child");
        assert!(both.1.contains("register u8 pad_s3;\n    register u8 *dl;\n    u8 *sp68"));
        assert!(!both.1.contains("s32 mode;"));
        // The move alone is offered too, and never past another register declaration.
        assert!(out.iter().any(|(f, c)| f == SLOT && c.contains("s32 temp_s0;") && !c.contains("s32 mode;")));
        for (_, child) in &out {
            let order: Vec<usize> = ["temp_s0;", "var_s1;", "pad_s2;", "pad_s3;", "*dl;", "*st;"]
                .iter()
                .map(|n| child.find(n).unwrap())
                .collect();
            assert!(order.windows(2).all(|w| w[0] < w[1]), "register order kept: {child}");
        }
    }

    #[test]
    fn a_local_that_may_hold_more_than_a_byte_stays_a_word() {
        let source = SOURCE.replace("var_s1 = D_8011FC52;", "var_s1 = 0x100;");
        let out = run(&source);
        let narrow = &out.iter().find(|(f, _)| f == NARROW).expect("narrow child").1;
        assert!(narrow.contains("register s32 var_s1;"));
        assert!(narrow.contains("register u8 temp_s0;"));
        let taken = SOURCE.replace("g(temp_s0 + var_s1);", "g(temp_s0 + var_s1); g((s32)&pad_s2); temp_s0++;");
        let out = run(&taken);
        let narrow = &out.iter().find(|(f, _)| f == NARROW).expect("narrow child").1;
        assert!(narrow.contains("register s32 pad_s2;"), "address taken");
        assert!(narrow.contains("register s32 temp_s0;"), "incremented");
        assert!(narrow.contains("register u8 pad_s3;"));
    }

    #[test]
    fn nothing_without_register_locals() {
        assert!(run("void f(void) {\n    s32 a;\n    a = 1;\n}\n").is_empty());
    }
}
