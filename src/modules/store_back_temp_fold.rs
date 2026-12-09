//! store_back_temp_fold: m2c's temporaries for updates of several lvalues (`t1 = v.x + s.x; t2 = v.z + s.z; t3 = v.y +
//! s.y; v.x = t1; v.y = t3; v.z = t2; f(t1, t3, t2);`) written as compound updates in the order of the stores, the
//! statement after them reading the lvalues (`v.x += s.x; v.y += s.y; v.z += s.z; f(v.x, v.y, v.z);`).
//!
//! The case (SN64 GCC 2.8.1, `-O2`, a 1,060-instruction N64 frame update, 1170 -> 910 with `goto_backward_loop` before
//! it and `guarded_counter_for_loop` after it): a position stepped by a vector each pass of a loop and handed to a call.
//! The fold alone scores the same; with the loop as a `for`, it is the target. Each temporary must be used only by its
//! store and the one statement after the stores.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "store_back_temp_fold",
    families: &["store_back_temp_fold"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "store_back_temp_fold";

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(t: &str) -> bool {
    !t.is_empty() && !t.chars().next().unwrap().is_ascii_digit() && t.chars().all(is_ident_char)
}

fn is_lvalue(t: &str) -> bool {
    !t.is_empty() && t.chars().all(|c| is_ident_char(c) || ".->[]".contains(c))
}

fn mentions(text: &str, word: &str) -> Vec<usize> {
    let b = text.as_bytes();
    text.match_indices(word)
        .map(|(s, _)| s)
        .filter(|&s| {
            let e = s + word.len();
            (s == 0 || !is_ident_char(b[s - 1] as char)) && (e >= b.len() || !is_ident_char(b[e] as char))
        })
        .collect()
}

/// `t = l OP r;`: (t, l, op, r).
fn update(line: &str) -> Option<(String, String, char, String)> {
    let (t, rhs) = line.trim().strip_suffix(';')?.split_once(" = ")?;
    for op in ['+', '-', '*', '/'] {
        if let Some((l, r)) = rhs.split_once(&format!(" {op} ")) {
            if is_ident(t) && is_lvalue(l.trim()) && !r.contains(" = ") {
                return Some((t.to_string(), l.trim().to_string(), op, r.trim().to_string()));
            }
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = find(source, name) else { return vec![] };
    let src: String = source.iter().collect();
    let pre: String = source[..s].iter().collect();
    let text: String = source[s..e.min(source.len())].iter().collect();
    let post: String = source[e.min(source.len())..].iter().collect();
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut n = 0;
    while n < lines.len() {
        let mut ups = vec![];
        let mut k = n;
        while k < lines.len() {
            match update(lines[k]) {
                Some(u) => ups.push(u),
                None => break,
            }
            k += 1;
        }
        if ups.len() < 2 {
            n += 1;
            continue;
        }
        // the stores back, one per temporary
        let mut order = vec![];
        let mut j = k;
        while j < lines.len() && order.len() < ups.len() {
            let Some((l, t)) = lines[j].trim().strip_suffix(';').and_then(|b| b.split_once(" = ")) else { break };
            let Some(i) = ups.iter().position(|u| u.0 == t.trim() && u.1 == l.trim()) else { break };
            if order.contains(&i) {
                break;
            }
            order.push(i);
            j += 1;
        }
        let next = lines.get(j).copied().unwrap_or("");
        let ok = order.len() == ups.len()
            && ups.iter().all(|u| mentions(&text, &u.0).len() == 3 + mentions(next, &u.0).len());
        if !ok {
            n = k;
            continue;
        }
        let ind: String = lines[n].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let mut new = String::new();
        for &i in &order {
            let (_, l, op, r) = &ups[i];
            new.push_str(&format!("{ind}{l} {op}= {r};\n"));
        }
        let mut after = next.to_string();
        for u in &ups {
            for p in mentions(&after.clone(), &u.0).into_iter().rev() {
                after.replace_range(p..p + u.0.len(), &u.1);
            }
        }
        let mut child: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
        child[n] = new;
        for c in child.iter_mut().take(j).skip(n + 1) {
            c.clear();
        }
        if j < lines.len() {
            child[j] = after;
        }
        let whole = format!("{pre}{}{post}", child.concat());
        if whole != src {
            out.push((cs(FAMILY), cs(&whole)));
        }
        n = j.max(n + 1);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "store_back_temp_fold.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const SRC: &str = "void f(void) {\n    f32 a;\n    f32 b;\n    f32 c;\n    do {\n        a = v.x + s.x;\n        c = v.z + s.z;\n        b = v.y + s.y;\n        v.x = a;\n        v.y = b;\n        v.z = c;\n        g(a, b, c);\n    } while (n);\n}\n";

    #[test]
    fn folds_the_temporaries_into_compound_updates() {
        let k = kids(SRC);
        assert_eq!(k, vec!["void f(void) {\n    f32 a;\n    f32 b;\n    f32 c;\n    do {\n        v.x += s.x;\n        v.y += s.y;\n        v.z += s.z;\n        g(v.x, v.y, v.z);\n    } while (n);\n}\n".to_string()]);
    }

    #[test]
    fn a_temporary_read_later_is_left_alone() {
        assert!(kids(&SRC.replace("    } while (n);", "        h(a);\n    } while (n);")).is_empty());
    }
}
