//! phantom_stack_array_retarget: a local array that exists only to reach a sibling array through an offset read
//! (`u8 sp[12];` read once as `(u8 *) sp + off - 0x10`, which lands in `sp10[]`) is dropped, and the read goes through
//! the sibling it really reaches (`(u8 *) sp10 + off`).
//!
//! A search or m2c pass that read the stack slot through the wrong array leaves an extra 12-16 bytes of frame (the
//! phantom array), and removing the array alone lets loop.c hoist the sibling's address into a saved register for both
//! of its uses. Read through the sibling by the byte offset the code already computed, the frame and the unhoisted
//! `addu v0,sp,off; lw 0x10(v0)` both come out right. SN GCC 2.7.2 (as0004, -O1) on a 429-instruction N64 scene-slot
//! builder: 16 -> 0 (the frame was 0x58 where the target has 0x48). Children: for every other local array, the read
//! retargeted with the trailing constant kept, and with it dropped.
use super::csource::{blank, find};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "phantom_stack_array_retarget";
const LIMIT: usize = 12;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 1002,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Every whole-word occurrence of `word` in `clean[lo..hi]`.
fn uses(clean: &[char], word: &[char], lo: usize, hi: usize) -> Vec<usize> {
    let mut out = vec![];
    let mut at = lo;
    while at + word.len() <= hi {
        if clean[at..].starts_with(word)
            && (at == 0 || !ident(clean[at - 1]))
            && !clean.get(at + word.len()).is_some_and(|c| ident(*c))
        {
            out.push(at);
            at += word.len();
        } else {
            at += 1;
        }
    }
    out
}

/// Local array declarations in the body: (line start, line end after the newline, name).
fn arrays(clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize, Text)> {
    let mut out = vec![];
    let mut start = lo;
    while start < hi {
        let end = clean[start..hi].iter().position(|c| *c == '\n').map_or(hi, |p| start + p + 1);
        let line: String = clean[start..end].iter().collect();
        let t = line.trim();
        if let (Some(open), true) = (t.find('['), t.ends_with("];") && !t.contains('=') && !t.contains('(')) {
            let head = &t[..open];
            let name: String = head.chars().rev().take_while(|c| ident(*c)).collect::<Vec<_>>().into_iter().rev().collect();
            let ty = head[..head.len() - name.len()].trim();
            if !name.is_empty() && !ty.is_empty() && !ty.starts_with("extern") && !ty.starts_with("static") {
                out.push((start, end, name.chars().collect()));
            }
        }
        start = end;
    }
    out
}

/// The `+ K` / `- K` constant right after the parenthesis that closes the expression holding `at`, if any.
fn trailing_constant(clean: &[char], at: usize, hi: usize) -> Option<(usize, usize)> {
    let mut depth = 0i32;
    let mut i = at;
    while i < hi {
        match clean[i] {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    // out of the expression holding the array: past any further closing parentheses
                    let mut j = i + 1;
                    while j < hi && (clean[j] == ' ' || clean[j] == ')') {
                        j += 1;
                    }
                    let close_end = j;
                    if j < hi && (clean[j] == '+' || clean[j] == '-') {
                        let mut k = j + 1;
                        while k < hi && clean[k] == ' ' {
                            k += 1;
                        }
                        let num = k;
                        while k < hi && (clean[k].is_ascii_hexdigit() || clean[k] == 'x' || clean[k] == 'X') {
                            k += 1;
                        }
                        if k > num && clean[num].is_ascii_digit() {
                            let mut a = close_end;
                            while a > i + 1 && clean[a - 1] == ' ' {
                                a -= 1;
                            }
                            return Some((a, k));
                        }
                    }
                    return None;
                }
            }
            ';' => return None,
            _ => {}
        }
        i += 1;
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((lo, hi)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let hi = hi.min(clean.len());
    let Some(body) = clean[lo..hi].iter().position(|c| *c == '{').map(|p| lo + p + 1) else { return vec![] };
    let locals = arrays(&clean, body, hi);
    let mut out = vec![];
    for (ds, de, phantom) in &locals {
        let found = uses(&clean, phantom, *de, hi);
        if found.len() != 1 {
            continue;
        }
        let at = found[0];
        for (_, _, sibling) in locals.iter().filter(|l| &l.2 != phantom) {
            let mut word = cs("((u8 *) ");
            word.extend_from_slice(sibling);
            word.push(')');
            let mut kept = source[..*ds].to_vec();
            kept.extend_from_slice(&source[*de..at]);
            kept.extend_from_slice(&word);
            kept.extend_from_slice(&source[at + phantom.len()..]);
            if let Some((a, b)) = trailing_constant(&clean, at + phantom.len(), hi) {
                let mut dropped = source[..*ds].to_vec();
                dropped.extend_from_slice(&source[*de..at]);
                dropped.extend_from_slice(&word);
                dropped.extend_from_slice(&source[at + phantom.len()..a]);
                dropped.extend_from_slice(&source[b..]);
                out.push((cs(FAMILY), dropped));
            }
            out.push((cs(FAMILY), kept));
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "phantom_stack_array_retarget.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn retargets_the_one_read_through_the_phantom_array() {
        let src = "void f(void) {\n  s32 sp10[3];\n  u8 sp[12];\n  s32 o;\n  sp10[i] = 1;\n  o = i * 4;\n  x = *(s32 *) (((s8 *) at(sp, o)) - 0x10);\n}\n";
        let out = all(src);
        let exact = out.iter().find(|t| t.contains("x = *(s32 *) (((s8 *) at(((u8 *) sp10), o)));")).expect("dropped child");
        assert!(!exact.contains("u8 sp[12];"));
        assert!(out.iter().any(|t| t.contains("at(((u8 *) sp10), o)) - 0x10)")));
    }

    #[test]
    fn leaves_arrays_used_more_than_once() {
        let src = "void f(void) {\n  s32 a[3];\n  s32 b[3];\n  a[0] = b[0];\n  a[1] = b[1];\n}\n";
        assert!(all(src).is_empty());
    }
}
