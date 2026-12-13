//! Rust-only repair: locals set just before a loop to a float literal or an address, written as that value in the loop.
//!
//! m2c reads loop.c's hoisted invariants back as locals set in the loop's preheader: `scale = 1.0f; pBuf = buf;
//! pColor = &color; do { draw(pBuf, scale, pColor); ... } while (...);`. The game wrote the literal and the address at
//! each use, and loop.c hoisted them itself. The two sources are not the same to the compiler: a user local is one
//! pseudo with its own refs and live length in global.c's priorities, while loop.c's hoisted copies are new pseudos
//! placed in its own order (after the float constant, here); and the uses written inline make the loop longer when
//! loop.c decides what else to hoist (`threshold * savings * lifetime >= insn_count`, loop.c move_movables), so a string
//! address the target loads inside the loop stays there. A 683-instruction save-file menu (SN64 GCC 2.8.1, `-O2`) went
//! 80 -> 0 with all three written inline at once (the float literal alone scored 120, one pointer alone 60 and 210).
//!
//! Offered for `V = L;` (L a float literal, a name or `&name`) in a block that is not inside a loop, followed by plain
//! statements and then a loop, when the loop never writes V or takes its address and the next mention of V after the
//! loop (if any) assigns it. Children: each local alone, the address locals together, the locals of one loop together,
//! and all of them together.
//!
//! Also offered for an integer local set to a masked name (`V = x & 0xFF;`, written `(x & 0xFF)` at each use) when the
//! loop never writes `x`: a 3,000-instruction N64 model drawer (SN64 GCC 2.8.1) set `alpha = var & 0xFF; k = 255.0f;`
//! before its vertex loops and divided by them inside. Written inline, the `andi` and the float literal become two more
//! invariants the vertex loop hoists, so loop.c doubles `insn_count` twice more for the moved-once invariants of the
//! enclosing loop (move_movables, "halved since already moved") and leaves that loop's triangle command constant
//! (`0x05000000`) in the triangle loop's preheader as the target has it; the frame grew to the target's 0x1b0 and the
//! score fell 13809 -> 7435. The float literal alone changed nothing.
use super::integer_repair_support::{defines_mention, edit, view_with_defines};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "preheader_local_inline",
    families: &["preheader_local_inline"],
    needs: &["source", "name"],
    order: 60,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "preheader_local_inline";

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn close_of(clean: &[char], open: usize) -> Option<usize> {
    let (o, c) = match clean.get(open)? {
        '{' => ('{', '}'),
        '(' => ('(', ')'),
        _ => return None,
    };
    let mut depth = 0i64;
    for (i, &ch) in clean.iter().enumerate().skip(open) {
        if ch == o {
            depth += 1;
        } else if ch == c {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn skip_ws(clean: &[char], mut i: usize) -> usize {
    while i < clean.len() && clean[i].is_whitespace() {
        i += 1;
    }
    i
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn starts_word(clean: &[char], i: usize, w: &str) -> bool {
    let n = w.len();
    i + n <= clean.len() && s(&clean[i..i + n]) == w && clean.get(i + n).map_or(true, |c| !is_word(*c)) && (i == 0 || !is_word(clean[i - 1]))
}

/// Whether position `at` lies inside the body of a `do`, `for` or `while` loop (within the function's body).
fn inside_loop(clean: &[char], opening: usize, at: usize) -> bool {
    let mut stack: Vec<bool> = vec![];
    let mut i = opening + 1;
    while i < at {
        match clean[i] {
            '{' => {
                let mut k = i;
                while k > 0 && clean[k - 1].is_whitespace() {
                    k -= 1;
                }
                let mut is_loop = k >= 2 && s(&clean[k - 2..k]) == "do" && (k == 2 || !is_word(clean[k - 3]));
                if !is_loop && k > 0 && clean[k - 1] == ')' {
                    // find the matching '('
                    let mut depth = 0i64;
                    let mut j = k - 1;
                    loop {
                        match clean[j] {
                            ')' => depth += 1,
                            '(' => {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                            _ => {}
                        }
                        if j == 0 {
                            break;
                        }
                        j -= 1;
                    }
                    while j > 0 && clean[j - 1].is_whitespace() {
                        j -= 1;
                    }
                    for w in ["for", "while"] {
                        let n = w.len();
                        if j >= n && s(&clean[j - n..j]) == w && (j == n || !is_word(clean[j - n - 1])) {
                            is_loop = true;
                        }
                    }
                }
                stack.push(is_loop);
            }
            '}' => {
                stack.pop();
            }
            _ => {}
        }
        i += 1;
    }
    stack.iter().any(|b| *b)
}

/// The end (exclusive) of the loop statement starting at `i` (`do`, `for` or `while`).
fn loop_end(clean: &[char], i: usize) -> Option<usize> {
    if starts_word(clean, i, "do") {
        let b = skip_ws(clean, i + 2);
        if clean.get(b) != Some(&'{') {
            return None;
        }
        let c = close_of(clean, b)?;
        let w = skip_ws(clean, c + 1);
        if !starts_word(clean, w, "while") {
            return None;
        }
        let p = skip_ws(clean, w + 5);
        let pc = close_of(clean, p)?;
        let semi = skip_ws(clean, pc + 1);
        return (clean.get(semi) == Some(&';')).then_some(semi + 1);
    }
    for w in ["for", "while"] {
        if starts_word(clean, i, w) {
            let p = skip_ws(clean, i + w.len());
            let pc = close_of(clean, p)?;
            let b = skip_ws(clean, pc + 1);
            if clean.get(b) != Some(&'{') {
                return None;
            }
            return Some(close_of(clean, b)? + 1);
        }
    }
    None
}

struct Site {
    stmt: (usize, usize),
    uses: Vec<(usize, usize)>,
    value: String,
    address: bool,
    loop_at: usize,
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    // A one-line `#define` beside the locals (an agent's `#define cx c[0]`) is blanked in `clean`; a local a macro reads
    // is left alone, since its uses inside the macro text would keep the removed local.
    let Some((part, defines)) = view_with_defines(source, name) else { return vec![] };
    let clean = &part.clean;
    let assign = re(r"(?m)^[ \t]*([A-Za-z_]\w*)\s*=\s*((?&)\s*[A-Za-z_]\w*|[A-Za-z_]\w*\s*&\s*(?:0[xX][0-9A-Fa-f]+|[0-9]+)[uU]?|[A-Za-z_]\w*|[0-9]+\.[0-9]*(?:[eE][-+]?[0-9]+)?[fF])\s*;");
    let mut sites: Vec<Site> = vec![];
    for m in finditer(&assign, clean, part.opening, part.end) {
        let var = s(&clean[m[2].unwrap()..m[3].unwrap()]);
        let value = s(&source[m[4].unwrap()..m[5].unwrap()]).replace(' ', "");
        if value == var || defines_mention(&defines, &var) {
            continue;
        }
        let float = value.starts_with(|c: char| c.is_ascii_digit());
        let masked = !float && !value.starts_with('&') && value.contains('&');
        let address = !float && !masked;
        let source_name = if masked { value.split('&').next().unwrap_or("").to_string() } else { String::new() };
        if masked && source_name == var {
            continue;
        }
        if address && value.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        // the local is declared in the function (`T *var;` for an address, `f32 var;` for a literal)
        let decl = if float {
            re(&format!(r"\b(?:f32|float)\s+{var}\s*;"))
        } else if masked {
            re(&format!(r"\b(?:[su](?:8|16|32)|(?:unsigned\s+|signed\s+)?(?:int|short|char|long))\s+{var}\s*;"))
        } else {
            re(&format!(r"\*\s*{var}\s*;"))
        };
        if decl.search(&clean[part.opening..part.end].to_vec(), 0).is_none() {
            continue;
        }
        let start = m[2].unwrap();
        let semi = m[1].unwrap();
        if inside_loop(clean, part.opening, start) {
            continue;
        }
        // plain statements, then a loop
        let mut i = skip_ws(clean, semi);
        let mut loop_at = None;
        while i < part.end {
            if starts_word(clean, i, "do") || starts_word(clean, i, "for") || starts_word(clean, i, "while") {
                loop_at = Some(i);
                break;
            }
            let Some(next) = (i..part.end).find(|&k| clean[k] == ';' || clean[k] == '{' || clean[k] == '}') else { break };
            if clean[next] != ';' {
                break;
            }
            if re(&format!(r"\b{var}\b")).search(&clean[i..next].to_vec(), 0).is_some() {
                break;
            }
            i = skip_ws(clean, next + 1);
        }
        let Some(loop_at) = loop_at else { continue };
        let Some(lend) = loop_end(clean, loop_at) else { continue };
        let body = clean[loop_at..lend].to_vec();
        let writes = re(&format!(r"(?:(?&)\s*{var}\b|\b{var}\s*(?:[-+*/%&|^]?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{var}\b)"));
        if writes.search(&body, 0).is_some() {
            continue;
        }
        if masked {
            let w = source_name.as_str();
            let writes_source = re(&format!(r"(?:(?&)\s*{w}\b|\b{w}\s*(?:[-+*/%&|^]?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{w}\b)"));
            if writes_source.search(&body, 0).is_some() {
                continue;
            }
        }
        // after the loop: the next mention assigns it, or there is none
        let mention = re(&format!(r"(?<![\w.>]){var}\b"));
        let after = clean[lend..part.end].to_vec();
        if let Some(h) = mention.search(&after, 0) {
            let at = h[1].unwrap();
            let rest = s(&after[at..]);
            let rest = rest.trim_start();
            if !(rest.starts_with('=') && !rest.starts_with("==")) {
                continue;
            }
        }
        let uses: Vec<(usize, usize)> = finditer(&mention, clean, loop_at, lend).iter().map(|u| (u[0].unwrap(), u[1].unwrap())).collect();
        if uses.is_empty() {
            continue;
        }
        let mut le = semi;
        while le < source.len() && source[le] != '\n' {
            le += 1;
        }
        let ls = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let stmt = if source[ls..start].iter().all(|c| *c == ' ' || *c == '\t') && source[semi..le].iter().all(|c| c.is_whitespace()) {
            (ls, (le + 1).min(source.len()))
        } else {
            (start, semi)
        };
        let value = if masked { format!("({})", value.replace('&', " & ")) } else { value };
        sites.push(Site { stmt, uses, value, address, loop_at });
    }
    let build = |chosen: &[&Site]| -> Text {
        let mut edits = vec![];
        for site in chosen {
            edits.push((site.stmt.0, site.stmt.1, vec![]));
            for &(a, b) in &site.uses {
                let next = skip_ws(clean, b);
                let tight = matches!(clean.get(next), Some('[') | Some('.')) || s(&clean[next..(next + 2).min(clean.len())]) == "->";
                let v = if site.value.starts_with('&') && tight { format!("({})", site.value) } else { site.value.clone() };
                edits.push((a, b, cs(&v)));
            }
        }
        edits.sort_by_key(|e| e.0);
        edit(source, &edits)
    };
    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |t: Text, out: &mut Vec<(Text, Text)>| {
        if t != source && seen.insert(t.clone()) {
            out.push((cs(FAMILY), t));
        }
    };
    for site in &sites {
        push(build(&[site]), &mut out);
    }
    let addresses: Vec<&Site> = sites.iter().filter(|x| x.address).collect();
    if addresses.len() > 1 {
        push(build(&addresses), &mut out);
    }
    let mut loops: Vec<usize> = sites.iter().map(|x| x.loop_at).collect();
    loops.dedup();
    for l in loops {
        let group: Vec<&Site> = sites.iter().filter(|x| x.loop_at == l).collect();
        if group.len() > 1 {
            push(build(&group), &mut out);
        }
    }
    if sites.len() > 1 {
        let all: Vec<&Site> = sites.iter().collect();
        push(build(&all), &mut out);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "preheader_local_inline.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(void) {\n    char buf[32];\n    Color color;\n    f32 scale;\n    char *pBuf;\n    Color *pColor;\n    s32 i;\n    i = 0;\n    scale = 1.0f;\n    pColor = &color;\n    pBuf = buf;\n    do {\n        g(pBuf, scale, pColor);\n        i++;\n    } while (i < 16);\n    scale = 1.0f;\n    g(buf, scale, &color);\n}\n";

    #[test]
    fn writes_every_preheader_local_inline_together() {
        let res = variants(&cs(SRC), &cs("f"));
        let all = s(&res.last().unwrap().1);
        assert!(all.contains("    i = 0;\n    do {\n        g(buf, 1.0f, &color);"), "{all}");
        assert!(all.contains("} while (i < 16);\n    scale = 1.0f;\n    g(buf, scale, &color);"), "{all}");
        // each alone, the two addresses, all three
        assert_eq!(res.len(), 5);
    }

    #[test]
    fn writes_a_masked_local_with_the_float_literal_of_its_loop() {
        let src = "void f(u8 a, u8 *p) {\n    f32 k;\n    s32 t;\n    s32 i;\n    g(a);\n    k = 255.0f;\n    t = a & 0xFF;\n    i = 0;\n    for (;;) {\n        if (i < 4) {\n            p[i] = ((f32) t / k) * p[i];\n            i++;\n            continue;\n        }\n        break;\n    }\n}\n";
        let res = variants(&cs(src), &cs("f"));
        let texts: Vec<String> = res.iter().map(|(_, t)| s(t)).collect();
        assert!(texts.iter().any(|t| t.contains("p[i] = ((f32) (a & 0xFF) / 255.0f) * p[i];") && !t.contains("t = a & 0xFF;") && !t.contains("k = 255.0f;")), "{texts:?}");
        assert!(texts.iter().any(|t| t.contains("((f32) (a & 0xFF) / k)")), "{texts:?}");
    }

    #[test]
    fn leaves_a_masked_local_whose_source_the_loop_writes() {
        let src = "void f(s32 a, s32 *p) {\n    s32 t;\n    s32 i;\n    t = a & 0xFF;\n    for (i = 0; i < 4; i++) {\n        p[i] = t;\n        a++;\n    }\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }

    #[test]
    fn leaves_a_local_read_after_the_loop() {
        let src = "void f(void) {\n    char buf[32];\n    char *p;\n    s32 i;\n    p = buf;\n    for (i = 0; i < 4; i++) {\n        g(p);\n    }\n    g(p);\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }

    #[test]
    fn leaves_a_local_the_loop_writes() {
        let src = "void f(void) {\n    char buf[32];\n    char *p;\n    s32 i;\n    p = buf;\n    for (i = 0; i < 4; i++) {\n        g(p);\n        p++;\n    }\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
    #[test]
    fn writes_the_literal_beside_a_define_in_the_body() {
        // A 435-instruction N64 actor-collision thread (KMC GCC 2.7.2): the saved best named two array elements with
        // `#define`s beside its locals, which hid the whole function from this family. The float literal written at its
        // uses was the last step to the match (3764 -> 0).
        let src = "void f(void) {\n    f32 c[4];\n#define cx c[0]\n    f32 step;\n    s32 i;\n    while (g & 1) h(1);\n    step = 12.8f;\n    for (;;) {\n        h(1);\n        cx = cx * step;\n    }\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 1);
        let t = s(&res[0].1);
        assert!(t.contains("cx = cx * 12.8f;") && !t.contains("step = 12.8f;") && t.contains("#define cx c[0]"), "{t}");
    }

    #[test]
    fn leaves_a_local_a_define_reads() {
        let src = "void f(void) {\n    f32 c[4];\n    f32 step;\n#define half (step * 0.5f)\n    s32 i;\n    step = 12.8f;\n    for (;;) {\n        c[0] = half;\n        c[1] = step;\n    }\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
