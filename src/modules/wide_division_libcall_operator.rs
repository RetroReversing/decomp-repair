//! wide_division_libcall_operator: a call to the 64-bit runtime division helper written back as the `/` or `%` it
//! came from.
//!
//! An N64 game built with SN GCC 2.8.1 (`-G0 -mips3 -O2`) stores `((osGetTime() - last) << 6) / 3000` into a word:
//! the compiler emits a call to libgcc's `__udivdi3` (split as `func_800570C0`, `u64 f(u64, u64)`), and m2c writes that
//! call. Written as the call, the 64-bit result comes back through the normal call-value path: cc1 leaves a `use` of
//! `$v0` after the call and the store's `%hi` takes `$v0`; written as `/`, the division is a libcall block whose value
//! keeps `$v0:$v1` live up to the store, so the `%hi` goes to `$a1` as in the target (10 -> 0; no other spelling of the
//! call, its arguments or the store moved that register). No family turned a helper call back into an operator.
//!
//! Shapes read: a call `F(A, B)` inside the function where `F` is `__udivdi3`/`__divdi3` (children with `/`),
//! `__umoddi3`/`__moddi3` (`%`), or any name the file declares with a prototype of two 64-bit integer parameters and
//! a 64-bit integer result (`u64 F(u64, u64);`): a split helper's name does not say which it is, so both `/` and `%`
//! are offered and the judge picks. Each child rewrites one call site, plus one child that rewrites every site of a
//! helper at once. The left operand is cast to the helper's type when its type is not visible in the text
//! (`(u64) A / B`), and offered uncast too: a cast to the operand's own type is no change, a cast of a narrower one is
//! the conversion the call's prototype made.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "wide_division_libcall_operator",
    families: &["wide_division_libcall_operator"],
    needs: &["source", "name"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "wide_division_libcall_operator";
const LIMIT: usize = 12;
const WIDE: &str = r"(?:u64|s64|unsigned\s+long\s+long|(?:signed\s+)?long\s+long)";

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// The helpers this file can be rewritten for: (name, operators, the helper's own operand type).
fn helpers(clean: &[char], body: (usize, usize)) -> Vec<(String, Vec<char>, String)> {
    let mut out: Vec<(String, Vec<char>, String)> = vec![
        ("__udivdi3".into(), vec!['/'], "u64".into()),
        ("__divdi3".into(), vec!['/'], "s64".into()),
        ("__umoddi3".into(), vec!['%'], "u64".into()),
        ("__moddi3".into(), vec!['%'], "s64".into()),
    ];
    let proto = re_m(&format!(
        r"^[ \t]*(?:extern\s+)?({WIDE})\s+({IDENT})\s*\(\s*({WIDE})(?:\s+{IDENT})?\s*,\s*({WIDE})(?:\s+{IDENT})?\s*\)\s*;"
    ));
    let mut at = 0;
    while let Some(m) = proto.search(clean, at) {
        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        at = end.max(start + 1);
        if start >= body.0 && start < body.1 {
            continue;
        }
        let name = s(&clean[m[4].unwrap()..m[5].unwrap()]);
        let left = s(&clean[m[6].unwrap()..m[7].unwrap()]);
        if out.iter().any(|(n, _, _)| *n == name) {
            continue;
        }
        let unsigned = left.starts_with('u');
        out.push((name, vec!['/', '%'], if unsigned { "u64".into() } else { "s64".into() }));
    }
    out
}

/// The two top-level arguments of the call whose `(` is at `open`: (end of the call, first, second).
fn arguments(clean: &[char], open: usize, limit: usize) -> Option<(usize, (usize, usize), (usize, usize))> {
    let mut depth = 0i32;
    let mut comma = None;
    for i in open..limit {
        match clean[i] {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    let comma = comma?;
                    return Some((i + 1, (open + 1, comma), (comma + 1, i)));
                }
            }
            ',' if depth == 1 => {
                if comma.is_some() {
                    return None;
                }
                comma = Some(i);
            }
            ';' => return None,
            _ => {}
        }
    }
    None
}

/// `x` alone when it is one name or number, else `(x)`.
fn wrap(x: &str) -> String {
    if re(&format!(r"\A(?:{IDENT}|(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\Z")).search(&cs(x), 0).is_some() {
        x.to_string()
    } else {
        format!("({x})")
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    if hi <= lo {
        return vec![];
    }
    let clean = &part.clean;
    let mut out: Vec<(Text, Text)> = vec![];
    let push = |out: &mut Vec<(Text, Text)>, child: Text| {
        if out.len() < LIMIT && child != source && !out.iter().any(|(_, c)| *c == child) {
            out.push((cs(FAMILY), child));
        }
    };
    for (helper, operators, kind) in helpers(clean, (part.opening, part.end)) {
        let call = re(&format!(r"\b{helper}\s*\("));
        // (call start, call end, first operand, second operand)
        let mut sites = vec![];
        let mut at = lo;
        while let Some(m) = call.search(&clean[..hi], at) {
            let (start, open) = (m[0].unwrap(), m[1].unwrap() - 1);
            at = open + 1;
            // Not a member or a declaration's name.
            let before = clean[..start].iter().rev().find(|c| !c.is_whitespace()).copied();
            if matches!(before, Some('.') | Some('>') | Some('&')) || before.map_or(false, |c| c.is_ascii_alphanumeric() || c == '_') {
                continue;
            }
            let Some((end, a, b)) = arguments(clean, open, hi) else { continue };
            let (a, b) = (s(&source[a.0..a.1]).trim().to_string(), s(&source[b.0..b.1]).trim().to_string());
            if a.is_empty() || b.is_empty() {
                continue;
            }
            sites.push((start, end, a, b));
        }
        if sites.is_empty() {
            continue;
        }
        for &op in &operators {
            for cast in [false, true] {
                let form = |a: &str, b: &str| {
                    let left = if cast { format!("({kind}) {}", wrap(a)) } else { wrap(a) };
                    cs(&format!("({left} {op} {})", wrap(b)))
                };
                if sites.len() > 1 {
                    let all: Vec<_> = sites.iter().map(|(st, en, a, b)| (*st, *en, form(a, b))).collect();
                    push(&mut out, edit(source, &all));
                }
                for (st, en, a, b) in &sites {
                    push(&mut out, edit(source, &[(*st, *en, form(a, b))]));
                }
            }
        }
    }
    out
}

pub fn dispatch(function: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if function != "wide_division_libcall_operator.variants" {
        return None;
    }
    let found = variants(&text(args[0]), &text(args[1]));
    Some(list(&found, |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEST: &str = "void func_800527A0(s32);
u64 func_800570C0(u64, u64);
u64 osGetTime(void);
extern u32 D_8009DB70;
extern u64 D_800A2100;

void f(void)
{
    u64 now = osGetTime();
    D_8009DB70 = (u32)func_800570C0((now - D_800A2100) << 6, 3000);
    func_800527A0(0);
}
";

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, c)| s(&c)).collect()
    }

    #[test]
    fn writes_the_prototyped_helper_as_division_and_remainder() {
        let found = children(BEST);
        assert_eq!(found.len(), 4, "{found:?}");
        assert!(found[0].contains("    D_8009DB70 = (u32)(((now - D_800A2100) << 6) / 3000);\n"), "{}", found[0]);
        assert!(found[1].contains("(u32)((u64) ((now - D_800A2100) << 6) / 3000);"), "{}", found[1]);
        assert!(found[2].contains("(u32)(((now - D_800A2100) << 6) % 3000);"), "{}", found[2]);
        // The prototype outside the function stays.
        assert!(found.iter().all(|c| c.contains("u64 func_800570C0(u64, u64);")));
    }

    #[test]
    fn named_helpers_get_their_own_operator_and_every_site() {
        let src = "void f(s64 a, s64 b) {
    g(__divdi3(a, b), __divdi3(b, 7));
}
";
        let found = children(src);
        assert!(found[0].contains("g((a / b), (b / 7));"), "{}", found[0]);
        assert!(found.iter().any(|c| c.contains("g((a / b), __divdi3(b, 7));")));
        assert!(found.iter().all(|c| !c.contains('%')));
    }

    #[test]
    fn declines_other_calls() {
        // A 32-bit prototype is not the 64-bit helper.
        assert!(children("u32 h(u32, u32);\nvoid f(u32 a) {\n    a = h(a, 3);\n}\n").is_empty());
        // Three arguments.
        assert!(children("u64 h(u64, u64);\nvoid f(u64 a) {\n    a = h(a, 3, 4);\n}\n").is_empty());
        // No call at all.
        assert!(children("u64 h(u64, u64);\nvoid f(u64 a) {\n    a = a + 1;\n}\n").is_empty());
    }
}
