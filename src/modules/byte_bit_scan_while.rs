//! Rust-only repair: m2c's backward-`goto` scan for the lowest set bit of a byte parameter, written as the
//! `while (!(bits & 1)) { bits >>= 1; i++; if (i >= N) return FALLBACK; } return RESULT;` loop it stands for, with the
//! byte shifted in place; also with the never-read parameters m2c put just before the byte taken out of the signature.
//!
//! m2c renders that loop as a peeled `if (!(bits & 1))` around a label, a wide carrier (`v = 0xFF & bits`), a shifted
//! temporary, the bound test, `if (shifted & 1) return RESULT;` (its "Duplicate return node") and the carrier masked
//! back to a byte before the `goto`. Compiled, the carrier and the temporary are extra pseudos: SN GCC 2.8.1 then keeps
//! a duplicate `jr $ra; move $v0, $zero` epilogue for the peeled test and colours the byte copy in another register.
//! The draft also had a float `unused_parameter` before the byte, so the byte came from `$a2` where the target reads
//! `$a1`. Neither edit helps alone (the loop alone: 225 -> 30, the parameter alone: 225 -> 230); together they are exact.
//!
//! Children: the loop alone; and the loop with the one, two, ... never-read parameters right before the byte dropped
//! (nearest first), so the byte moves one argument register per child.
//!
//! Measured on a 17-instruction N64 bit-scan leaf, `sn-n64-281 -G0 -mips3 -O2 -mgas -meb -mcpu=VR4300 -mhard-float
//! -mfp64`: saved best 225, second child 0. `byte_bit_walk_with_fallback` covers only the table-returning form with
//! `s32 *` results and a two-parameter signature.

use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{close, group, re};
use super::csource::sub;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "byte_bit_scan_while",
    families: &["byte_bit_scan_while"],
    needs: &["source", "name"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "byte_bit_scan_while";
/// How many never-read parameters before the byte a child may drop.
const DROPS: usize = 3;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// The text with m2c's and the search's fences (`do {`, `} while (0);`, bare braces, empty statements) taken out, and
/// its whitespace collapsed: only used to read the statements of the scan, never written back.
fn flat(t: &str) -> String {
    let t = sub(&re(r"\}\s*while\s*\(\s*0\s*\)\s*;"), &cs(t), &cs(" "));
    let t = sub(&re(r"\bdo\s*\{"), &t, &cs(" "));
    let t: Text = t.into_iter().map(|c| if c == '{' || c == '}' { ' ' } else { c }).collect();
    let t = sub(&re(r";(?:\s*;)+"), &t, &cs(";"));
    s(&sub(&re(r"\s+"), &t, &cs(" "))).trim().to_string()
}

fn word(t: &str, name: &str) -> bool {
    re(&format!(r"\b{name}\b")).search(&cs(t), 0).is_some()
}

fn is_one(n: &str) -> bool {
    matches!(n.to_ascii_lowercase().as_str(), "1" | "1u" | "0x1" | "0x1u")
}

fn is_byte_mask(n: &str) -> bool {
    matches!(n.to_ascii_lowercase().as_str(), "0xff" | "0xffu" | "255" | "255u")
}

struct Scan {
    index: String,
    bits: String,
    limit: String,
    fallback: String,
    result: String,
    temps: Vec<String>,
}

/// Reads the scan from the flattened body (declarations, then the scan to the end). `None` when anything else is there.
fn scan(body: &str, params: &[(String, String)]) -> Option<Scan> {
    let id = IDENT;
    let num = NUMBER;
    let decl = r"(?:(?:unsigned|signed|const|register|volatile|[su](?:8|16|32)|char|short|int|long)\s+)+";
    let shape = re(&format!(concat!(
        r"\A(?P<decls>(?:{decl}{id}\s*;\s*)*)",
        r"(?P<index>{id})\s*=\s*0\s*;\s*",
        r"if\s*\(\s*(?:!\s*\(\s*(?P<bits>{id})\s*&\s*(?P<one>{num})\s*\)|\(\s*(?P<bits2>{id})\s*&\s*(?P<one2>{num})\s*\)\s*==\s*0)\s*\)\s*",
        r"(?P<inner>(?:{decl}{id}\s*;\s*)*)",
        r"(?P<carrier>{id})\s*=\s*(?:(?P<m1>{num})\s*&\s*(?P<b1>{id})|(?P<b2>{id})\s*&\s*(?P<m2>{num})|(?P<b3>{id}))\s*;\s*",
        r"(?P<label>{id})\s*:\s*",
        r"(?P<temp>{id})\s*=\s*(?P=carrier)\s*>>\s*(?P<one3>{num})\s*;\s*",
        r"(?:(?P<shifted>{id})\s*=\s*(?P=temp)\s*;\s*)?",
        r"(?P<tail>.*?)",
        r"goto\s+(?P=label)\s*;\s*",
        r"return\s+(?P<result>[^;]+?)\s*;\s*\Z"
    ), decl = decl, id = id, num = num));
    let text = cs(body);
    let m = shape.match_at(&text, 0)?;
    let g = |k: &str| -> Option<String> {
        let n = shape.names[k];
        match (m[2 * n], m[2 * n + 1]) {
            (Some(a), Some(b)) => Some(text[a..b].iter().collect()),
            _ => None,
        }
    };
    let index = g("index")?;
    let bits = g("bits").or_else(|| g("bits2"))?;
    if !is_one(&g("one").or_else(|| g("one2"))?) || !is_one(&g("one3")?) {
        return None;
    }
    let carrier = g("carrier")?;
    let source = g("b1").or_else(|| g("b2")).or_else(|| g("b3"))?;
    let mask = g("m1").or_else(|| g("m2"));
    if source != bits || mask.as_deref().is_some_and(|m| !is_byte_mask(m)) {
        return None;
    }
    // The byte must be a narrow unsigned parameter, so `bits >>= 1` is the carrier masked back to a byte.
    let (kind, _) = params.iter().find(|(_, n)| *n == bits)?;
    if !re(r"\A(?:u8|unsigned\s+char)\Z").search(&cs(kind), 0).is_some() {
        return None;
    }
    let temp = g("temp")?;
    let shifted = g("shifted").unwrap_or_else(|| temp.clone());
    let tail = g("tail")?;
    let increment = re(&format!(
        r"\A{index}\s*(?:\+=\s*1|\+\+|=\s*{index}\s*\+\s*1)\s*;\s*if\s*\(\s*{index}\s*>=\s*(?P<limit>{num})\s*\)\s*return\s+(?P<fallback>[^;]+?)\s*;\s*(?P<rest>.*)\Z"
    ));
    let tt = cs(&tail);
    let im = increment.match_at(&tt, 0)?;
    let limit = s(group(&tt, &im, increment.names["limit"]));
    let fallback = s(group(&tt, &im, increment.names["fallback"]));
    let rest = s(group(&tt, &im, increment.names["rest"]));
    // The rest, in any order: `x = shifted & 1;`, `carrier = shifted & 0xFF;` and `if (shifted & 1 | x) return R;`.
    let mut test_local: Option<String> = None;
    let mut found: Option<String> = None;
    let mut remasked = false;
    let statement = re(&format!(
        r"\A\s*(?:if\s*\(\s*(?P<cond>[^()]*(?:\([^()]*\))?[^()]*)\s*\)\s*return\s+(?P<ret>[^;]+?)\s*;|(?P<dst>{id})\s*=\s*(?P<src>{id})\s*&\s*(?P<k>{num})\s*;)\s*"
    ));
    let mut text = cs(&rest);
    while !text.is_empty() {
        let sm = statement.match_at(&text, 0)?;
        let end = sm[1]?;
        let n = |k: &str| {
            let i = statement.names[k];
            sm[2 * i].map(|a| s(&text[a..sm[2 * i + 1].unwrap()]))
        };
        if let Some(cond) = n("cond") {
            if found.is_some() {
                return None;
            }
            let cond = cond.trim().to_string();
            let direct = re(&format!(r"\A\(?\s*{shifted}\s*&\s*(?P<k>{num})\s*\)?\Z"));
            let ok = match direct.match_at(&cs(&cond), 0) {
                Some(dm) => is_one(&s(group(&cs(&cond), &dm, direct.names["k"]))),
                None => test_local.as_deref() == Some(cond.as_str()),
            };
            if !ok {
                return None;
            }
            found = Some(n("ret")?);
        } else {
            let (dst, src, k) = (n("dst")?, n("src")?, n("k")?);
            if src != shifted {
                return None;
            }
            if dst == carrier && is_byte_mask(&k) && !remasked {
                remasked = true;
            } else if is_one(&k) && test_local.is_none() && found.is_none() && dst != carrier && dst != index && dst != bits {
                test_local = Some(dst);
            } else {
                return None;
            }
        }
        text = text[end..].to_vec();
    }
    let result = g("result")?;
    if !remasked || found.as_deref().map(str::trim) != Some(result.trim()) {
        return None;
    }
    let mut temps = vec![carrier, temp, shifted];
    temps.extend(test_local);
    temps.sort();
    temps.dedup();
    // The values the rewrite keeps must not read the temporaries, and the names must be distinct.
    for t in &temps {
        if *t == index || *t == bits || word(&result, t) || word(&fallback, t) {
            return None;
        }
    }
    if index == bits || word(&fallback, &bits) || word(&result, &bits) {
        return None;
    }
    // Declarations inside the peeled `if` may only be the temporaries.
    let inner = g("inner").unwrap_or_default();
    for d in re(&format!(r"({id})\s*;")).find_all(&cs(&inner)) {
        if !temps.contains(&s(group(&cs(&inner), &d, 1))) {
            return None;
        }
    }
    let _ = g("decls");
    Some(Scan { index, bits, limit, fallback, result, temps })
}

/// `(type, name)` for each parameter, or `None` for an unnamed or unusual list.
fn parameters(list: &str) -> Option<Vec<(String, String)>> {
    let list = list.trim();
    if list.is_empty() || list == "void" {
        return Some(vec![]);
    }
    let one = re(&format!(r"\A\s*(?P<kind>[^,]*?[\s*])(?P<name>{IDENT})\s*\Z"));
    list.split(',')
        .map(|p| {
            let t = cs(p);
            let m = one.match_at(&t, 0)?;
            Some((s(group(&t, &m, one.names["kind"])).trim().to_string(), s(group(&t, &m, one.names["name"]))))
        })
        .collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let head = &part.clean[..part.opening];
    let signature = re(&format!(r"\b{}\s*\((?P<params>[^()]*)\)\s*\Z", s(name)));
    let Some(sig) = signature.search(head, 0) else { return vec![] };
    let (p0, p1) = (sig[2 * signature.names["params"]].unwrap(), sig[2 * signature.names["params"] + 1].unwrap());
    let Some(params) = parameters(&s(&head[p0..p1])) else { return vec![] };
    let Some(shut) = close(&part.clean, part.opening, '{', '}') else { return vec![] };
    let body = s(&part.clean[part.opening + 1..shut - 1]);
    if body.contains('#') {
        return vec![];
    }
    let Some(found) = scan(&flat(&body), &params) else { return vec![] };

    // Declarations kept: every one in the body before the scan that is not a temporary.
    let decls = re(&format!(r"\A\s*((?:[A-Za-z_][\w\s\*]*?\b{IDENT}\s*;\s*)*)"));
    let flat_body = flat(&body);
    let fb = cs(&flat_body);
    let mut kept = String::new();
    if let Some(dm) = decls.match_at(&fb, 0) {
        let one = re(&format!(r"([A-Za-z_][\w\s\*]*?)\b({IDENT})\s*;"));
        let dtext = cs(&s(group(&fb, &dm, 1)));
        for d in one.find_all(&dtext) {
            let n = s(group(&dtext, &d, 2));
            if !found.temps.contains(&n) {
                kept.push_str(&format!("    {}{};\n", s(group(&dtext, &d, 1)).trim_end().to_string() + " ", n));
            }
        }
    }
    let Scan { index, bits, limit, fallback, result, .. } = &found;
    let replacement = format!(
        "\n{kept}\n    {index} = 0;\n    while (!({bits} & 1)) {{\n        {bits} >>= 1;\n        {index} += 1;\n        if ({index} >= {limit}) {{\n            return {fallback};\n        }}\n    }}\n    return {result};\n"
    );
    let loop_child = edit(source, &[(part.opening + 1, shut - 1, cs(&replacement))]);
    let mut out = vec![(cs(FAMILY), loop_child)];

    // Drop the never-read parameters right before the byte, nearest first.
    let at = params.iter().position(|(_, n)| n == bits).unwrap();
    let new_body = format!("{replacement}{fallback}{result}");
    let mut dropped = 0;
    while dropped < DROPS && dropped < at {
        let (_, n) = &params[at - dropped - 1];
        if word(&new_body, n) {
            break;
        }
        dropped += 1;
        let list: Vec<String> = params
            .iter()
            .enumerate()
            .filter(|(i, _)| *i + dropped < at || *i >= at)
            .map(|(_, (k, n))| if k.ends_with('*') { format!("{k}{n}") } else { format!("{k} {n}") })
            .collect();
        let list = if list.is_empty() { "void".to_string() } else { list.join(", ") };
        out.push((
            cs(FAMILY),
            edit(source, &[(p0, p1, cs(&list)), (part.opening + 1, shut - 1, cs(&replacement))]),
        ));
    }
    out
}

pub fn dispatch(function: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if function != "byte_bit_scan_while.variants" {
        return None;
    }
    let found = variants(&text(args[0]), &text(args[1]));
    Some(list(&found, |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAVED: &str = "s32 func_8003FE98(s32 arg0, f32 unused_parameter, u8 arg1) {
    s32 var_v1;
    u32 temp_a0;
    u32 var_v0;
    u32 temp;

    var_v1 = 0;
    if (!(arg1 & 1)) {
        var_v0 = 0xFF & arg1;
loop_2:
        temp = var_v0 >> 1;
        do { temp_a0 = temp;
        var_v1 += 1;
        if (var_v1 >= 5) {
            return -1;
        } } while (0);
        if (temp_a0 & 1) {
            /* Duplicate return node #5. Try simplifying control flow for better match */
            return var_v1;
        }
        do { do { var_v0 = temp_a0 & 0xFF; } while (0); } while (0);
        goto loop_2;
    }
    return var_v1;
}
";

    const LOOP: &str = "    var_v1 = 0;
    while (!(arg1 & 1)) {
        arg1 >>= 1;
        var_v1 += 1;
        if (var_v1 >= 5) {
            return -1;
        }
    }
    return var_v1;
";

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("func_8003FE98")).into_iter().map(|(_, c)| s(&c)).collect()
    }

    #[test]
    fn writes_the_loop_and_drops_the_padding_parameter() {
        let found = children(SAVED);
        assert_eq!(found.len(), 3, "{found:?}");
        assert!(found[0].contains(LOOP), "{}", found[0]);
        assert!(found[0].starts_with("s32 func_8003FE98(s32 arg0, f32 unused_parameter, u8 arg1) {"));
        assert!(found[0].contains("    s32 var_v1;\n"));
        assert!(!found[0].contains("temp_a0") && !found[0].contains("var_v0") && !found[0].contains("goto"));
        // The measured exact child: the float padding dropped, the byte in the second argument register.
        assert!(found[1].starts_with("s32 func_8003FE98(s32 arg0, u8 arg1) {"), "{}", found[1]);
        assert!(found[1].contains(LOOP));
        assert!(found[2].starts_with("s32 func_8003FE98(u8 arg1) {"));
        for child in &found {
            assert!(child.ends_with("    return var_v1;\n}\n"), "{child}");
        }
    }

    #[test]
    fn reads_the_plain_draft_and_a_test_local() {
        let plain = SAVED.replace("do { ", "{ ").replace("} while (0);", "}");
        assert_eq!(children(&plain).len(), 3);
        let local = SAVED.replace(
            "if (temp_a0 & 1) {",
            "temp = temp_a0 & 1;\n        if (temp) {",
        );
        let found = children(&local);
        assert_eq!(found.len(), 3, "{local}");
        assert!(found[1].contains(LOOP));
    }

    #[test]
    fn declines_other_shapes() {
        for source in [
            SAVED.replace("u8 arg1", "s32 arg1"),
            SAVED.replace("temp_a0 & 0xFF", "temp_a0 & 0x7F"),
            SAVED.replace("var_v0 >> 1", "var_v0 >> 2"),
            SAVED.replace("return -1;", "return temp_a0;"),
            SAVED.replace("            return var_v1;\n        }", "            return 7;\n        }"),
            SAVED.replace("goto loop_2;", "arg0 += 1;\n        goto loop_2;"),
        ] {
            assert!(children(&source).is_empty(), "{source}");
        }
    }

    #[test]
    fn keeps_a_read_parameter() {
        let read = SAVED.replace("return -1;", "return arg0;").replace("f32 unused_parameter, ", "");
        let found = children(&read);
        assert_eq!(found.len(), 1);
        assert!(found[0].contains("return arg0;"));
    }

    #[test]
    fn the_loop_agrees_with_the_draft_for_every_byte_and_limit() {
        for bits in 0..=u8::MAX {
            for limit in 1..=8 {
                let draft = {
                    let mut i = 0;
                    if bits & 1 != 0 {
                        i
                    } else {
                        let mut carrier = u32::from(bits);
                        loop {
                            let shifted = carrier >> 1;
                            i += 1;
                            if i >= limit { break -1; }
                            if shifted & 1 != 0 { break i; }
                            carrier = shifted & 0xff;
                        }
                    }
                };
                let rewritten = {
                    let (mut i, mut b) = (0, bits);
                    loop {
                        if b & 1 != 0 { break i; }
                        b >>= 1;
                        i += 1;
                        if i >= limit { break -1; }
                    }
                };
                assert_eq!(draft, rewritten, "byte {bits}, limit {limit}");
            }
        }
    }
}
