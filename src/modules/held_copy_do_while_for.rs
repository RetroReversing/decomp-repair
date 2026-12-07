//! m2c's guarded `do`/`while` over a held copy of a global pointer, written as the `for` loop it came from:
//!
//! ```c
//! t = G; i = 0;                       for (i = 0; i != ((u8 *) G)[0x84] - 1; i++)
//! if (i != COND(t)) {                 {
//!   do { BODY(t); i++; t = G; }   =>     BODY(G);
//!   while (i != COND(t));             }
//! }
//! ```
//!
//! The held copy is a second pseudo the loop reloads; the target loaded `G` into one register and copied it (`move
//! $v1,$v0`) before the entry test, which only the `for` spelling gives. The condition's accessor
//! (`(*((u8 *) inline_fn((char *) t, 0x84)))`) is offered both as written and as a plain index, which kept the
//! entry test's registers (a 771-instruction menu state machine: 115 -> 0 with the plain index).
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "held_copy_do_while_for",
    families: &["held_copy_do_while_for"],
    needs: &["source", "name"],
    order: 434,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "held_copy_do_while_for";

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn ident(t: &str) -> bool {
    !t.is_empty() && t.chars().all(is_ident)
}

fn replace_word(text: &str, word: &str, by: &str) -> String {
    let mut out = String::new();
    let mut i = 0;
    while let Some(p) = text[i..].find(word) {
        let at = i + p;
        let end = at + word.len();
        let ok = (at == 0 || !is_ident(text[..at].chars().last().unwrap()))
            && text[end..].chars().next().is_none_or(|c| !is_ident(c));
        out.push_str(&text[i..at]);
        out.push_str(if ok { by } else { word });
        i = end;
    }
    out.push_str(&text[i..]);
    out
}

/// `(*((T *) inline_fn((char *) P, K)))` written `((T *) P)[K]`, everywhere in `cond`.
fn plain_index(cond: &str) -> String {
    let mut out = cond.to_string();
    while let Some(at) = out.find("(*((") {
        let rest = &out[at + 4..];
        let Some(ty_end) = rest.find(" *) inline_fn((char *) ") else { break };
        let ty = &rest[..ty_end];
        let args = &rest[ty_end + " *) inline_fn((char *) ".len()..];
        let Some((p, tail)) = args.split_once(", ") else { break };
        let Some((k, tail)) = tail.split_once(")))") else { break };
        if !ident(ty) || !ident(p) || k.contains('(') {
            break;
        }
        let new = format!("(({ty} *) {p})[{k}]");
        let consumed = out.len() - tail.len();
        out = format!("{}{}{}", &out[..at], new, &out[consumed..]);
    }
    out
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    if !src.contains("do") || !src.contains("while (") {
        return vec![];
    }
    let lines: Vec<&str> = src.split('\n').collect();
    let tr = |i: usize| lines.get(i).map(|l| l.trim()).unwrap_or("");
    let mut out = vec![];
    for a in 0..lines.len().saturating_sub(4) {
        // `t = G;` `i = 0;` `if (i != COND)`
        let Some((t, g)) = tr(a).strip_suffix(';').and_then(|s| s.split_once(" = ")) else { continue };
        if !ident(t) || !ident(g) {
            continue;
        }
        let Some(i) = tr(a + 1).strip_suffix(" = 0;") else { continue };
        if !ident(i) {
            continue;
        }
        let Some(cond) = tr(a + 2).strip_prefix(&format!("if ({i} != ")).and_then(|c| c.strip_suffix(')')) else {
            continue;
        };
        if tr(a + 3) != "{" || replace_word(cond, t, "") == cond {
            continue;
        }
        let Some(d) = (a + 4..lines.len()).find(|&k| tr(k) == "do") else { continue };
        if tr(d + 1) != "{" {
            continue;
        }
        let close = format!("while ({i} != {cond});");
        let Some(w) = (d + 2..lines.len()).find(|&k| tr(k) == close) else { continue };
        if w < d + 5 || tr(w - 1) != "}" || tr(w - 2) != format!("{t} = {g};") || tr(w - 3) != format!("{i}++;") || tr(w + 1) != "}" {
            continue;
        }
        let decls = lines[a + 4..d].join("\n");
        let body = lines[d + 2..w - 3].join("\n");
        if body.contains(&format!("{t} =")) && replace_word(&body, &format!("{t} ="), "") != body {
            continue;
        }
        let indent: String = lines[d].chars().take_while(|c| c.is_whitespace()).collect();
        let rest_body = replace_word(&body, t, g);
        for c in [plain_index(&replace_word(cond, t, g)), replace_word(cond, t, g)] {
            let mut text: Vec<String> = lines[..a].iter().map(|l| l.to_string()).collect();
            text.push(lines[a + 3].to_string());
            if !decls.is_empty() {
                text.push(decls.clone());
            }
            text.push(format!("{indent}for ({i} = 0; {i} != {c}; {i}++)"));
            text.push(format!("{indent}{{"));
            text.push(rest_body.clone());
            text.push(format!("{indent}}}"));
            text.extend(lines[w + 1..].iter().map(|l| l.to_string()));
            let child = cs(&text.join("\n"));
            if !out.iter().any(|(_, x)| *x == child) {
                out.push((cs(FAMILY), child));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "held_copy_do_while_for.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_the_for_loop() {
        let src = cs("s32 f(void)\n{\n  void *t;\n  s32 i;\n      t = gameState;\n      i = 0;\n      if (i != ((*((u8 *) inline_fn((char *) t, 0x84))) - 1))\n    {\n      s32 r = 8;\n      do\n      {\n        x = *((u8 *) inline_fn((char *) inline_fn(t, i * 5), 0x2928));\n        if (x == r) break;\n        i++;\n        t = gameState;\n      }\n      while (i != ((*((u8 *) inline_fn((char *) t, 0x84))) - 1));\n    }\n  return 0;\n}\n");
        let v = variants(&src, &cs("f"));
        assert_eq!(v.len(), 2);
        let t: String = v[0].1.iter().collect();
        assert!(t.contains("    {\n      s32 r = 8;\n      for (i = 0; i != (((u8 *) gameState)[0x84] - 1); i++)\n      {\n        x = *((u8 *) inline_fn((char *) inline_fn(gameState, i * 5), 0x2928));"));
        assert!(t.contains("        if (x == r) break;\n      }\n    }\n  return 0;"));
        assert!(!t.contains("do\n"));
        let u: String = v[1].1.iter().collect();
        assert!(u.contains("i != ((*((u8 *) inline_fn((char *) gameState, 0x84))) - 1); i++)"));
    }
}
