//! Rust-only repair: m2c's `T = V; V -= 1; } while (T > 0);` and `V = X - 1; if (X <= 0)` written `V--`.
//!
//! Also the returned local carried in the dead counter parameter. An N64 fill routine on KMC GCC 2.7.2: 135 -> 0.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "countdown_post_decrement",
    families: &["countdown_post_decrement"],
    needs: &["source", "name"],
    order: 218,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "countdown_post_decrement";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let clean = &part.clean;
    let body = &clean[part.opening..end];
    let mut text: String = source[part.opening..end].iter().collect();
    let replace = |text: &mut String, pattern: &str, build: &dyn Fn(&dyn Fn(usize) -> String) -> Option<String>| {
        let regex = re_m(pattern);
        let chars = cs(text);
        let mut out = String::new();
        let mut from = 0;
        for m in regex.find_all(&chars) {
            let group = |k: usize| chars[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].iter().collect::<String>();
            if let Some(new) = build(&group) {
                out.extend(&chars[from..m[0].unwrap()]);
                out.push_str(&new);
                from = m[1].unwrap();
            }
        }
        out.extend(&chars[from..]);
        *text = out;
    };
    // the guard: `V = X - 1; if (X <= 0)` leaves V equal to X after `X--`, so V takes X's name
    let guard = re_m(r"^([ \t]*)([A-Za-z_]\w*) = ([A-Za-z_]\w*) - 1;[ \t]*\n[ \t]*if \(\3 <= 0\) \{");
    let chars = cs(&text);
    if let Some(g) = guard.search(&chars, 0) {
        let group = |k: usize| chars[g[2 * k].unwrap()..g[2 * k + 1].unwrap()].iter().collect::<String>();
        let (indent, counter, held) = (group(1), group(2), group(3));
        if counter != held {
            let word = re(&format!(r"(?<![\w.>]){counter}\b"));
            let rest: Text = super::csource::sub(&word, &chars[g[1].unwrap()..].to_vec(), &cs(&held));
            text = chars[..g[0].unwrap()].iter().collect::<String>() + &format!("{indent}if ({held}-- <= 0) {{") + &rest.iter().collect::<String>();
        }
    }
    // the bottom test of a countdown
    replace(&mut text, r"^[ \t]*([A-Za-z_]\w*) = ([A-Za-z_]\w*);[ \t]*\n[ \t]*\2 -= 1;[ \t]*\n([ \t]*)\} while \(\1 > 0\);", &|g| Some(format!("{}}} while ({}-- > 0);", g(3), g(2))));
    if text == source[part.opening..end].iter().collect::<String>() {
        return vec![];
    }
    let mut counted = source.to_vec();
    counted.splice(part.opening..end, text.chars());
    let mut out = vec![(cs(FAMILY), counted.clone())];
    // the returned local takes the name of a parameter the countdown left dead
    let Some(open) = clean[..part.opening].iter().rposition(|&c| c == '(') else { return out };
    let list: Text = clean[open..part.opening].to_vec();
    let returned = re(r"return (var_\w+);").search(body, 0).map(|m| body[m[2].unwrap()..m[3].unwrap()].iter().collect::<String>());
    let Some(local) = returned else { return out };
    for p in re(r"(?:s32|u32) ([A-Za-z_]\w*)\s*(?=[,)])").find_all(&list) {
        let parameter: String = list[p[2].unwrap()..p[3].unwrap()].iter().collect();
        // nothing reads it once the local is live
        let after = re(&format!(r"(?<![\w.>]){local} = ")).search(&cs(&text), 0).and_then(|m| m[0]);
        let Some(after) = after else { continue };
        if !re(&format!(r"(?<![\w.>]){parameter}\b")).find_all(&cs(&text)[after..].to_vec()).is_empty() {
            continue;
        }
        let renamed: Text = super::csource::sub(&re(&format!(r"(?<![\w.>]){local}\b")), &cs(&text), &cs(&parameter));
        let renamed: String = renamed.iter().collect();
        let declaration = re_m(&format!(r"^[ \t]*(?:s32|u32) {parameter};[ \t]*\n"));
        let chars = cs(&renamed);
        // the local's declaration now carries the parameter's name
        let Some(d) = declaration.search(&chars, 0) else { continue };
        let mut child = source.to_vec();
        child.splice(part.opening..end, chars[..d[0].unwrap()].iter().chain(&chars[d[1].unwrap()..]).copied());
        out.push((cs(FAMILY), child));
    }
    out.truncate(4);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "countdown_post_decrement.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_countdown_and_the_return_move() {
        let src = "s32 f(s32 n, s32 a) {\n    s32 var_a;\n\n    var_a = n + 1;\n    a = n - 1;\n    if (n <= 0) {\n        return var_a;\n    }\n    do {\n        t = a;\n        a -= 1;\n    } while (t > 0);\n    return var_a;\n}\n";
        let out = variants(&cs(src), &cs("f"));
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("if (n-- <= 0)") && text.contains("} while (n-- > 0);"), "{text}");
    }
}
