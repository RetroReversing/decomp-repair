//! call_args_before_stores: a call whose arguments read memory, just after assignments that store to a global or
//! through a pointer, with those arguments read first into new block-scoped locals:
//! `saved = G; G = s; f(p->a, p->b);` as `{ __typeof__((p->a) + 0) callArg = p->a; ...; saved = G; G = s;
//! f(callArg, callArg1); }`.
//!
//! sched1 may not move a load above a store that might alias it, so in source order the argument loads stay after the
//! global's store, and the store's own load and the call's delay slot are scheduled around them. The target loaded the
//! arguments first (`lw $a0, 0x14($s3); lhu $a1, 0x30($s3); lw $s0, %lo(G)($v0); jal; sw $s5, %lo(G)($v0)`): a
//! 714-instruction N64 model loader (SN64 GCC 2.8.1 `-O2 -mfp64`) went 3395 -> 2425 with one child. The locals take
//! the arguments' promoted types (`(a) + 0`): a `u16` local cost 760 of that where an `int` one did not. One child per
//! number of preceding assignments moved over (the nearest first), up to three.
//!
//! `store_value_before_stores` does the same for a store whose value reads memory (`p->a = 0; p->b = 0; p->c = q->d;`
//! as `{ T callArg = q->d; p->a = 0; p->b = 0; p->c = callArg; }`): the same loader's last three statements wanted the
//! load first and the store last (2385 -> 2325). `late_load_store_hoist` moves the whole store up instead, and reads
//! `PTR(p, 4)` macros as calls.
//!
//! A store also gets a second child whose local takes the destination's type (`__typeof__(*(s16 *)p) callArg = ...`),
//! which is the conversion the store makes anyway. A 1071-instruction text-strip renderer (SN GCC 2.7.2) stored
//! `x + q->pitch + 1` through `*(s16 *)cursor`: the promoted `int` local kept the halfword load signed (`lh`) and early
//! (1762), while a 16-bit local let combine make it the target's `lhu`, after the stores (1287).
//!
//! The call may be an assignment's value (`flags[i] = f(C[i].a, ...);`), and a name that only indexes a store's left
//! side (`A[i].index = i;` writes `A`, not `i`) does not keep `C[i].a` from moving over it. A call with arguments past
//! the fourth gets one more child per count, with those read first: on MIPS o32 they are stored to the stack, and
//! with `sp` varying in `true_dependence` each such store keeps the loads written after it behind it. A KMC GCC 2.7.2
//! `-O2 -g` loop that set `A[i].index = i` and then called with nine arguments, eight of them members of `C[i]`, went
//! 1486 -> 50 with the stack arguments read first above the store (in argument order 1510, below the store 475).

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "call_args_before_stores",
    families: &["call_args_before_stores", "store_value_before_stores"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "call_args_before_stores";
const STORE_FAMILY: &str = "store_value_before_stores";
const LIMIT: usize = 8;
const STORE_LIMIT: usize = 24;
const MOVED: usize = 3;
/// Arguments an o32 call passes in registers; the rest are stored to the stack.
const REGISTERS: usize = 4;
const KEYWORDS: &[&str] = &["if", "else", "for", "while", "do", "switch", "case", "default", "return", "goto", "break", "continue", "sizeof"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// Index of the bracket closing the one at `open`, or `None`.
fn closing(text: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (k, &c) in text.iter().enumerate().skip(open) {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(k);
                }
            }
            _ => {}
        }
    }
    None
}

/// Top-level comma-separated pieces of `text`.
fn split_args(text: &str) -> Vec<String> {
    let (mut out, mut cur, mut depth) = (vec![], String::new(), 0i32);
    for c in text.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                out.push(cur.trim().to_string());
                cur.clear();
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    if !cur.trim().is_empty() || !out.is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

/// An argument worth reading early: not a plain name or literal, no assignment, increment or call to a function (a
/// lower-case name before `(`; upper-case names are taken for macros).
fn hoistable(arg: &str) -> bool {
    let plain = re(&format!(r"^(?:{IDENT}|-?(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*)$"));
    if arg.is_empty() || plain.search(&cs(arg), 0).is_some() {
        return false;
    }
    if arg.contains("++") || arg.contains("--") || re(r"[^=!<>]=(?!=)").search(&cs(arg), 0).is_some() {
        return false;
    }
    !calls_function(arg)
}

/// A member, element or pointer read, or an upper-case macro (`PTR(p, 4)`): what a store before it could alias.
fn reads_memory(text: &str) -> bool {
    re(r"->|\[|\b[A-Z_][A-Z0-9_]*\s*\(|(?:^|[=(,+\-*/&|^!~?:])\s*\*\s*[\w(]").search(&cs(text.trim()), 0).is_some()
}

/// A lower-case name before `(` (upper-case names are taken for macros, type names for casts).
fn calls_function(text: &str) -> bool {
    let call = re(&format!(r"\b({IDENT})\s*\("));
    let text = cs(text);
    call.find_all(&text).into_iter().any(|m| {
        let name = st(&text[m[2].unwrap()..m[3].unwrap()]);
        name.chars().any(|c| c.is_ascii_lowercase()) && !re(r"^(?:[su](?:8|16|32|64)|f32|f64|int|char|short|long|unsigned|signed|void|float|double|sizeof)$").search(&cs(&name), 0).is_some()
    })
}

/// The written variable of a simple assignment statement (`x = e`, `x op= e`, `x++`), the left side's text, or `None`.
fn assigned(stmt: &str) -> Option<String> {
    let s = stmt.trim();
    let first = re(&format!(r"^({IDENT})")).search(&cs(s), 0).map(|m| st(&cs(s)[m[2].unwrap()..m[3].unwrap()]));
    if let Some(w) = &first {
        if KEYWORDS.contains(&w.as_str()) {
            return None;
        }
    }
    // a declaration: two names in a row, or a type then `*`
    if re(&format!(r"^{IDENT}\s+\**\s*{IDENT}")).search(&cs(s), 0).is_some() || re(&format!(r"^{IDENT}\s*\*+\s*{IDENT}\s*=")).search(&cs(s), 0).is_some() {
        return None;
    }
    let step = re(r"^([^;{}=]+?)\s*(?:\+\+|--)$");
    if let Some(m) = step.search(&cs(s), 0) {
        return Some(st(&cs(s)[m[2].unwrap()..m[3].unwrap()]));
    }
    let assign = re(r"^([^;{}=]+?)\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)[^;{}]+$");
    assign.search(&cs(s), 0).map(|m| st(&cs(s)[m[2].unwrap()..m[3].unwrap()]))
}

fn declared(text: &str, name: &str) -> bool {
    re(&format!(r"[\w*]\s+\**\s*\b{name}\s*[;,=)\[]")).search(&cs(text), 0).is_some()
}

fn mentions(text: &str, name: &str) -> bool {
    re(&format!(r"\b{name}\b")).search(&cs(text), 0).is_some()
}

/// The names a left side writes or reads: every identifier in it.
fn names(text: &str) -> Vec<String> {
    let t = cs(text);
    // what stands between `[` and `]` is read to find the place, not written
    let mut depth = vec![0i32; t.len() + 1];
    for (k, &c) in t.iter().enumerate() {
        depth[k + 1] = depth[k] + if c == '[' { 1 } else if c == ']' { -1 } else { 0 };
    }
    re(&format!(r"\b{IDENT}\b"))
        .find_all(&t)
        .into_iter()
        .filter(|m| depth[m[0].unwrap()] <= 0)
        .map(|m| st(&t[m[0].unwrap()..m[1].unwrap()]))
        // an upper-case name before `(` is a macro (`PTR(p, 4)`), not storage
        .filter(|w| !(w.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_') && text.contains(&format!("{w}("))))
        .collect()
}

fn fresh(source: &str, count: usize) -> Vec<String> {
    let mut out = vec![];
    let mut k = 0;
    while out.len() < count {
        let name = if k == 0 { "callArg".to_string() } else { format!("callArg{k}") };
        if !mentions(source, &name) {
            out.push(name);
        }
        k += 1;
    }
    out
}

/// Start of the statement that ends with the `;` at `semi` (just after the previous `;`, `{`, `}` or `:` at depth 0),
/// with its text; `None` when a bracket is open across it.
fn statement_before(clean: &[char], lo: usize, semi: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut k = semi;
    while k > lo {
        let c = clean[k - 1];
        match c {
            ')' | ']' => depth += 1,
            '(' | '[' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            ';' | '{' | '}' | ':' if depth == 0 => return Some(k),
            _ => {}
        }
        k -= 1;
    }
    Some(lo)
}

/// The simple assignments just before the statement at `start`, nearest first: `(their start, the left side)`.
fn preceding(clean: &[char], lo: usize, start: usize) -> Vec<(usize, String)> {
    let mut moved: Vec<(usize, String)> = vec![];
    let mut end = start;
    while moved.len() < MOVED {
        let mut j = end;
        while j > lo && clean[j - 1].is_whitespace() {
            j -= 1;
        }
        if j <= lo || clean[j - 1] != ';' {
            break;
        }
        let Some(s) = statement_before(clean, lo, j - 1) else { break };
        let text = st(&clean[s..j - 1]);
        let Some(lhs) = assigned(&text) else { break };
        let mut s2 = s;
        while s2 < j && clean[s2].is_whitespace() {
            s2 += 1;
        }
        moved.push((s2, lhs));
        end = s2;
    }
    moved
}

/// A store's left side: anything but a local the function declares.
fn is_store(whole: &str, lhs: &str) -> bool {
    let bare = re(&format!(r"^{IDENT}$")).search(&cs(lhs.trim()), 0).is_some();
    !bare || !declared(whole, lhs.trim())
}

struct Site {
    start: usize,
    end: usize,
    reads: Vec<String>,
    family: &'static str,
    /// A store's left side: a second child declares the temporary with its type.
    dest: Option<String>,
    /// The reads' places in the call when some are past the fourth argument and some are not: a second child reads
    /// those past the fourth first.
    places: Vec<usize>,
}

/// The orders the reads are declared in: as written, and with the arguments past the fourth (the stack's) first.
fn orders(site: &Site) -> Vec<Vec<usize>> {
    let plain: Vec<usize> = (0..site.reads.len()).collect();
    let stack: Vec<usize> = plain.iter().copied().filter(|&k| site.places.get(k).is_some_and(|&p| p >= REGISTERS)).collect();
    if stack.is_empty() || stack.len() == plain.len() {
        return vec![plain];
    }
    let first: Vec<usize> = stack.iter().copied().chain(plain.iter().copied().filter(|k| !stack.contains(k))).collect();
    vec![plain, first]
}

/// One child per number of preceding assignments moved over: the reads staged into new locals first, then the moved
/// assignments, then the statement with `rebuild(temps)`.
fn stage(source: &[char], part_clean: &[char], lo: usize, whole: &str, site: &Site, rebuild: &dyn Fn(&[String]) -> String, out: &mut Vec<(String, Text)>) {
    let limit = if site.family == FAMILY { LIMIT } else { STORE_LIMIT };
    let clean = part_clean;
    let source_text = st(source);
    let moved = preceding(clean, lo, site.start);
    let mut written: Vec<String> = vec![];
    let mut stores = false;
    for (s2, lhs) in moved.iter() {
        stores |= is_store(whole, lhs);
        for w in names(lhs) {
            if !written.contains(&w) {
                written.push(w);
            }
        }
        if !stores || site.reads.iter().any(|r| written.iter().any(|w| mentions(r, w))) {
            continue;
        }
        let indent: String = {
            let line = clean[..*s2].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            clean[line..*s2].iter().take_while(|c| **c == ' ' || **c == '\t').collect()
        };
        let temps = fresh(&source_text, site.reads.len());
        let middle = st(&source[*s2..site.start]);
        let mut types: Vec<Option<&str>> = vec![None];
        if let Some(dest) = &site.dest {
            types.push(Some(dest.as_str()));
        }
        for (ty, order) in types.iter().flat_map(|ty| orders(site).into_iter().map(move |o| (*ty, o))) {
            let mut text = String::from("{\n");
            for (t, r) in order.iter().map(|&k| (&temps[k], &site.reads[k])) {
                match ty {
                    None => text.push_str(&format!("{indent}  __typeof__(({r}) + 0) {t} = {r};\n")),
                    Some(d) => text.push_str(&format!("{indent}  __typeof__({d}) {t} = {r};\n")),
                }
            }
            for line in middle.trim_end().split('\n') {
                let l = line.trim_start();
                if !l.is_empty() {
                    text.push_str(&format!("{indent}  {l}\n"));
                }
            }
            text.push_str(&format!("{indent}  {}\n{indent}}}", rebuild(&temps)));
            let child = edit(source, &[(*s2, site.end, cs(&text))]);
            if child != source && !out.iter().any(|(_, t)| *t == child) {
                out.push((site.family.to_string(), child));
            }
            if out.len() >= limit {
                return;
            }
        }
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end - 1);
    let function = st(&clean[..part.end]);
    let head_start = function[..part.opening].rfind(|c| c == ';' || c == '}').map_or(0, |k| k + 1);
    let whole = st(&clean[head_start..part.end]);
    // a call statement, or one assignment whose value is the call (`dst = f(...)`, not a declaration)
    let call = re(&format!(r"(?<=[;{{}}])(\s*)((?:[^;{{}}=()]*?[^;{{}}=()!<>+\-*/%&|^\s]\s*=\s*)?)({IDENT})\s*\("));
    let mut out: Vec<(String, Text)> = vec![];
    for m in call.find_all(&clean[lo..hi]) {
        let callee = st(&clean[lo + m[6].unwrap()..lo + m[7].unwrap()]);
        if KEYWORDS.contains(&callee.as_str()) {
            continue;
        }
        let target = st(&clean[lo + m[4].unwrap()..lo + m[5].unwrap()]);
        if !target.is_empty() && (assigned(&format!("{target}0")).is_none() || target.contains("++") || target.contains("--")) {
            continue;
        }
        let open = lo + m[1].unwrap() - 1;
        let Some(close) = closing(clean, open) else { continue };
        let after: String = clean[close + 1..hi].iter().take_while(|c| c.is_whitespace() || **c == ';').collect();
        if !after.contains(';') {
            continue;
        }
        let semi = close + 1 + after.find(';').unwrap();
        let start = lo + m[4].unwrap();
        let args = split_args(&st(&clean[open + 1..close]));
        let lift: Vec<usize> = (0..args.len()).filter(|&k| hoistable(&args[k])).collect();
        if lift.is_empty() {
            continue;
        }
        let site = Site { start, end: semi + 1, reads: lift.iter().map(|&k| args[k].clone()).collect(), family: FAMILY, dest: None, places: lift.clone() };
        let head = st(&source[start..open]).trim_end().to_string();
        let rebuild = |temps: &[String]| {
            let mut new_args = args.clone();
            for (t, &k) in temps.iter().zip(&lift) {
                new_args[k] = t.clone();
            }
            format!("{head}({});", new_args.join(", "))
        };
        stage(source, clean, lo, &whole, &site, &rebuild, &mut out);
        if out.len() >= LIMIT {
            return out;
        }
    }
    // a store whose value reads memory, after other stores: the value read first
    let mut stores: Vec<(String, Text)> = vec![];
    let store = re(r"(?<=[;{}])(\s*)([^;{}=]+?)\s*=(?!=)\s*([^;{}]+?)\s*;");
    for m in store.find_all(&clean[lo..hi]) {
        let start = lo + m[4].unwrap();
        let lhs = st(&clean[start..lo + m[5].unwrap()]);
        let rhs = st(&clean[lo + m[6].unwrap()..lo + m[7].unwrap()]);
        if assigned(&format!("{lhs} = {rhs}")).is_none() || !is_store(&whole, &lhs) || !hoistable(&rhs) || !reads_memory(&rhs) || calls_function(&lhs) {
            continue;
        }
        let depth: i32 = clean[lo..start].iter().map(|&c| if c == '(' { 1 } else if c == ')' { -1 } else { 0 }).sum();
        if depth != 0 {
            continue;
        }
        let left = st(&source[start..lo + m[5].unwrap()]);
        let site = Site { start, end: lo + m[1].unwrap(), reads: vec![rhs.clone()], family: STORE_FAMILY, dest: Some(left.trim().to_string()), places: vec![] };
        let rebuild = |temps: &[String]| format!("{} = {};", left.trim_end(), temps[0]);
        stage(source, clean, lo, &whole, &site, &rebuild, &mut stores);
        if stores.len() >= STORE_LIMIT {
            break;
        }
    }
    stores.truncate(STORE_LIMIT);
    out.extend(stores);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_args_before_stores.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn arguments_are_read_before_the_global_store() {
        let src = "void f(Rec *model, s32 stream) {\n    s32 saved;\n\n    saved = D_8005E9FC;\n    D_8005E9FC = stream;\n    g(model->list, model->count);\n    D_8005E9FC = saved;\n}\n";
        let k = kids(src);
        assert_eq!(k.len(), 2, "{k:?}");
        assert!(
            k[0].contains("    saved = D_8005E9FC;\n    {\n      __typeof__((model->list) + 0) callArg = model->list;\n      __typeof__((model->count) + 0) callArg1 = model->count;\n      D_8005E9FC = stream;\n      g(callArg, callArg1);\n    }\n    D_8005E9FC = saved;\n"),
            "{}",
            k[0]
        );
        assert!(k[1].contains("    {\n      __typeof__((model->list) + 0) callArg = model->list;\n      __typeof__((model->count) + 0) callArg1 = model->count;\n      saved = D_8005E9FC;\n      D_8005E9FC = stream;\n      g(callArg, callArg1);\n    }\n"), "{}", k[1]);
    }

    #[test]
    fn macros_and_plain_arguments() {
        let k = kids("void f(u8 *m, s32 s) {\n    *gp = s;\n    h(PTR(m, 0x14), U16(m, 0x30), s, 4);\n}\n");
        assert_eq!(k.len(), 1, "{k:?}");
        assert!(k[0].contains("callArg = PTR(m, 0x14);") && k[0].contains("h(callArg, callArg1, s, 4);"), "{}", k[0]);
    }

    #[test]
    fn a_stored_value_is_read_before_the_stores() {
        let k = kids("void f(u8 *skin, u8 *model) {\n    PTR(skin, 0x10) = NULL;\n    S16(skin, 4) = 0;\n    PTR(skin, 0x14) = PTR(model, 0x18);\n}\n");
        assert_eq!(k.len(), 4, "{k:?}");
        assert!(
            k[2].contains("    {\n      __typeof__((PTR(model, 0x18)) + 0) callArg = PTR(model, 0x18);\n      PTR(skin, 0x10) = NULL;\n      S16(skin, 4) = 0;\n      PTR(skin, 0x14) = callArg;\n    }\n"),
            "{}",
            k[2]
        );
        assert!(k[3].contains("      __typeof__(PTR(skin, 0x14)) callArg = PTR(model, 0x18);\n"), "{}", k[3]);
        // a value that reads what was just stored, or a local destination, is left alone
        assert!(kids("void f(Rec *p, Rec *q) {\n    p->a = 0;\n    q->b = p->c;\n}\n").is_empty());
        assert!(kids("void f(Rec *p, Rec *q) {\n    s32 x;\n\n    p->a = 0;\n    x = q->c;\n    g(x);\n}\n").is_empty());
    }

    #[test]
    fn a_stored_value_can_take_the_destinations_type() {
        // #func_8005F2C8: an int local kept the halfword load signed and early; the store's own s16 gave the target's lhu
        let k = kids("void f(Vtx *v, Slot *q, s32 x) {\n    v->ba = 1;\n    v++;\n    *(s16 *)v = x + q->pitch + 1;\n}\n");
        assert!(
            k.iter().any(|c| c.contains("    {\n      __typeof__(*(s16 *)v) callArg = x + q->pitch + 1;\n      v->ba = 1;\n      v++;\n      *(s16 *)v = callArg;\n    }\n")),
            "{k:?}"
        );
        assert!(k.iter().any(|c| c.contains("__typeof__((x + q->pitch + 1) + 0) callArg")), "{k:?}");
        // call arguments keep their promoted type only
        assert!(kids("void f(Rec *p) {\n    G = 1;\n    g(p->a);\n}\n").iter().all(|c| !c.contains("__typeof__(p->a)")));
    }

    #[test]
    fn an_assigned_call_and_an_index_that_is_only_read() {
        // the call is an assignment's value, and `i` only indexes the store before it
        let src = "void f(void) {\n    u32 i;\n\n    for (i = 0; i < 6; i++) {\n        A[i].index = i;\n        flags[i] = g(C[i].a, C[i].b);\n    }\n}\n";
        let k = kids(src);
        assert_eq!(k.len(), 1, "{k:?}");
        assert!(
            k[0].contains("        {\n          __typeof__((C[i].a) + 0) callArg = C[i].a;\n          __typeof__((C[i].b) + 0) callArg1 = C[i].b;\n          A[i].index = i;\n          flags[i] = g(callArg, callArg1);\n        }\n"),
            "{}",
            k[0]
        );
        // a declaration's call, a compound assignment and a stepped destination are left alone; so is a store to
        // what the argument reads
        assert!(kids("void f(Rec *p) {\n    G = 1;\n    s32 x = g(p->a);\n}\n").is_empty());
        assert!(kids("void f(Rec *p, s32 x) {\n    G = 1;\n    x += g(p->a);\n}\n").is_empty());
        assert!(kids("void f(Rec *p, s32 *o) {\n    G = 1;\n    *o++ = g(p->a);\n}\n").is_empty());
        assert!(kids("void f(void) {\n    u32 i;\n\n    C[i].a = 1;\n    flags[i] = g(C[i].a);\n}\n").is_empty());
    }

    #[test]
    fn stack_arguments_are_read_first_in_a_second_child() {
        let src = "void f(Rec *p) {\n    G = 1;\n    g(p->a, p->b, p->c, 4, p->e, p->f);\n}\n";
        let k = kids(src);
        assert_eq!(k.len(), 2, "{k:?}");
        assert!(k[0].contains("callArg = p->a;\n      __typeof__((p->b) + 0) callArg1 = p->b;\n      __typeof__((p->c) + 0) callArg2 = p->c;\n      __typeof__((p->e) + 0) callArg3 = p->e;\n      __typeof__((p->f) + 0) callArg4 = p->f;\n      G = 1;\n      g(callArg, callArg1, callArg2, 4, callArg3, callArg4);"), "{}", k[0]);
        assert!(
            k[1].contains("    {\n      __typeof__((p->e) + 0) callArg3 = p->e;\n      __typeof__((p->f) + 0) callArg4 = p->f;\n      __typeof__((p->a) + 0) callArg = p->a;\n      __typeof__((p->b) + 0) callArg1 = p->b;\n      __typeof__((p->c) + 0) callArg2 = p->c;\n      G = 1;\n      g(callArg, callArg1, callArg2, 4, callArg3, callArg4);\n    }\n"),
            "{}",
            k[1]
        );
        // four arguments or fewer, or only stack arguments read memory: the one order
        assert_eq!(kids("void f(Rec *p) {\n    G = 1;\n    g(p->a, p->b, p->c, p->d);\n}\n").len(), 1);
        assert_eq!(kids("void f(Rec *p, s32 a) {\n    G = 1;\n    g(a, a, a, a, p->e, p->f);\n}\n").len(), 1);
    }

    #[test]
    fn left_alone() {
        // only locals written before the call; an argument reads what was stored; an argument calls a function; a
        // declaration before the call
        assert!(kids("void f(Rec *p) {\n    s32 x;\n\n    x = 1;\n    g(p->a, x);\n}\n").is_empty());
        assert!(kids("void f(Rec *p, s32 s) {\n    p->a = s;\n    g(p->a);\n}\n").is_empty());
        assert!(kids("void f(Rec *p, s32 s) {\n    G = s;\n    g(h(p));\n}\n").is_empty());
        assert!(kids("void f(Rec *p) {\n    s32 x = G;\n    g(p->a);\n}\n").is_empty());
    }
}
