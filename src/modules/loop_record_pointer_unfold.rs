//! A pointer local set to a global's address before a loop (`Menu *menu = (Menu *) (&D_X);`, the type a local
//! `typedef struct`) written as the global's own accesses inside the loop: offset-0 fields and addresses as
//! `(*(Menu *) &D_X).field`, the others through the source's `inline_fn` accessor
//! (`*(u8 *) inline_fn((char *) &D_X, 0xCD)`), and, in a second child, the constant locals declared beside it
//! (`s32 ready = 8;`) written as their literals.
//!
//! GCC 2.7.2's loop pass hoists each `reg = &D_X` the accesses make as a movable, and every hoist lowers the budget
//! (`threshold -= 3`, loop.c `move_movables`), so the address and the literals become the movables that use it up
//! before later invariants (a byte table's address, a constant 16): the target left those in the loop. The accessor
//! keeps cse from folding `reg + 0xCD` into a constant address after a call (cse.c `find_best_addr` folds a
//! `plus` address, never a plain register). Neither half moves the score alone on a 771-instruction menu state
//! machine; together 375 -> 115.
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_record_pointer_unfold",
    families: &["loop_record_pointer_unfold"],
    needs: &["source", "name"],
    order: 433,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "loop_record_pointer_unfold";
const NEAR: usize = 4;

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn number(t: &str) -> Option<i64> {
    let t = t.trim();
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()
    } else {
        t.parse().ok()
    }
}

fn size_of(ty: &str) -> Option<usize> {
    if ty.ends_with('*') {
        return Some(4);
    }
    match ty {
        "u8" | "s8" | "char" | "unsigned char" | "signed char" => Some(1),
        "u16" | "s16" | "short" | "unsigned short" => Some(2),
        "u32" | "s32" | "int" | "unsigned int" | "f32" | "float" => Some(4),
        _ => None,
    }
}

/// Field name -> (offset, type) for every scalar field; `None` when a member's size is unknown.
fn layout(body: &str) -> Option<Vec<(String, usize, String)>> {
    let mut off = 0usize;
    let mut out = vec![];
    for decl in body.split(';').map(str::trim).filter(|d| !d.is_empty()) {
        let (decl, count) = match decl.find('[') {
            Some(b) => (decl[..b].trim(), Some(number(decl[b + 1..].trim_end_matches(']'))? as usize)),
            None => (decl, None),
        };
        let split = decl.rfind(|c: char| !is_ident(c))?;
        let (ty, field) = (decl[..=split].trim().to_string(), decl[split + 1..].to_string());
        let size = size_of(&ty)?;
        off = off.div_ceil(size) * size;
        if count.is_none() {
            out.push((field, off, ty));
        }
        off += size * count.unwrap_or(1);
    }
    Some(out)
}

/// Every `typedef struct { ... } T;` in the text, with its fields.
fn typedefs(src: &str) -> Vec<(String, Vec<(String, usize, String)>)> {
    let mut out = vec![];
    let mut rest = 0;
    while let Some(p) = src[rest..].find("typedef struct") {
        let at = rest + p;
        let Some(o) = src[at..].find('{') else { break };
        let Some(c) = src[at + o..].find('}') else { break };
        let body = &src[at + o + 1..at + o + c];
        let after = &src[at + o + c + 1..];
        let name: String = after.trim_start().chars().take_while(|&ch| is_ident(ch)).collect();
        if let (false, Some(fields)) = (name.is_empty(), layout(body)) {
            out.push((name, fields));
        }
        rest = at + o + c + 1;
    }
    out
}

/// Replace `v->field` (and `&v->field`) where `v` stands alone.
fn unfold(text: &str, var: &str, ty: &str, global: &str, fields: &[(String, usize, String)]) -> Option<String> {
    let arrow = format!("{var}->");
    let mut out = String::new();
    let mut i = 0;
    let bytes = text;
    while let Some(p) = bytes[i..].find(&arrow) {
        let at = i + p;
        let before_ok = at == 0 || !is_ident(bytes[..at].chars().last().unwrap());
        let tail = &bytes[at + arrow.len()..];
        let field: String = tail.chars().take_while(|&c| is_ident(c)).collect();
        if !before_ok || field.is_empty() {
            out.push_str(&bytes[i..at + arrow.len()]);
            i = at + arrow.len();
            continue;
        }
        let (_, off, fty) = fields.iter().find(|(f, _, _)| *f == field)?;
        let addr = bytes[..at].ends_with('&');
        let rep = if *off == 0 || addr {
            format!("(*({ty} *) &{global}).{field}")
        } else {
            format!("*({fty} *) inline_fn((char *) &{global}, 0x{off:X})")
        };
        out.push_str(&bytes[i..at]);
        out.push_str(&rep);
        i = at + arrow.len() + field.len();
    }
    out.push_str(&bytes[i..]);
    Some(out)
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

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    if !src.contains("inline_fn(") || !src.contains("typedef struct") {
        return vec![];
    }
    let lines: Vec<&str> = src.split('\n').collect();
    let mut out = vec![];
    for (ty, fields) in typedefs(&src) {
        let head = format!("{ty} *");
        for (di, line) in lines.iter().enumerate() {
            let t = line.trim();
            let Some(rest) = t.strip_prefix(&head) else { continue };
            let var: String = rest.chars().take_while(|&c| is_ident(c)).collect();
            let Some(g) = rest[var.len()..].strip_prefix(&format!(" = ({ty} *) (&")).and_then(|g| g.strip_suffix(");"))
            else {
                continue;
            };
            if var.is_empty() || !g.chars().all(is_ident) {
                continue;
            }
            let before = lines[..di].join("\n");
            let after = lines[di + 1..].join("\n");
            let Some(body) = unfold(&after, &var, &ty, g, &fields) else { continue };
            if body == after || body.contains(&format!("{var}")) && replace_word(&body, &var, "") != body {
                continue;
            }
            let first = format!("{before}\n{body}");
            out.push((cs(FAMILY), cs(&first)));
            // The constant locals declared beside it, as literals.
            let mut text: Vec<String> = first.split('\n').map(str::to_string).collect();
            let anchor = di;
            let mut changed = false;
            for k in anchor.saturating_sub(NEAR)..(anchor + NEAR).min(text.len()) {
                let t = text[k].trim().to_string();
                let Some(r) = t.strip_prefix("s32 ").or_else(|| t.strip_prefix("int ")) else { continue };
                let Some((name, value)) = r.strip_suffix(';').and_then(|r| r.split_once(" = ")) else { continue };
                if !name.chars().all(is_ident) || number(value).is_none() {
                    continue;
                }
                let rest = text[k + 1..].join("\n");
                let replaced = replace_word(&rest, name, value);
                if replaced == rest {
                    continue;
                }
                let mut next: Vec<String> = text[..k].to_vec();
                next.extend(replaced.split('\n').map(str::to_string));
                text = next;
                changed = true;
                break;
            }
            if changed {
                out.push((cs(FAMILY), cs(&text.join("\n"))));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_record_pointer_unfold.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "inline static char *inline_fn(char *a, int b) { return a + b; }\ns32 f(void)\n{\n  s32 i;\n  {\n    typedef struct\n    {\n      s32 selection;\n      u8 pad[0xC8];\n      u8 prev;\n      u8 curr;\n      u8 next;\n      u8 pad2[5];\n      u8 fade;\n    } Menu;\n    s32 ready = 8;\n    Menu *menu = (Menu *) (&D_800BBE38);\n    for (i = 0; i != 4; i++)\n    {\n      if (check(i) == ready)\n      {\n        menu->selection = 1;\n        anim(&menu->fade);\n        menu->prev = menu->curr;\n        menu->next = 9;\n      }\n    }\n  }\n  return 0;\n}\n";

    #[test]
    fn writes_the_accesses_and_the_literal() {
        let v = variants(&cs(SRC), &cs("f"));
        assert_eq!(v.len(), 2);
        let t: String = v[0].1.iter().collect();
        assert!(!t.contains("Menu *menu"));
        assert!(t.contains("(*(Menu *) &D_800BBE38).selection = 1;"));
        assert!(t.contains("anim(&(*(Menu *) &D_800BBE38).fade);"));
        assert!(t.contains("*(u8 *) inline_fn((char *) &D_800BBE38, 0xCC) = *(u8 *) inline_fn((char *) &D_800BBE38, 0xCD);"));
        assert!(t.contains("*(u8 *) inline_fn((char *) &D_800BBE38, 0xCE) = 9;"));
        assert!(t.contains("== ready"));
        let u: String = v[1].1.iter().collect();
        assert!(u.contains("if (check(i) == 8)"));
        assert!(!u.contains("s32 ready"));
    }

    #[test]
    fn needs_the_accessor() {
        let src = SRC.replace("inline static char *inline_fn(char *a, int b) { return a + b; }\n", "");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
    }
}
