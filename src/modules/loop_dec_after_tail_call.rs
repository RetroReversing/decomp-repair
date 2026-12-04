//! Split `var = expr - 1;` into `var = expr; var--;` and sink `var -= 1;` to the end of
//! a `do { ... } while (var != -1);` loop body.

use super::pattern_repairs::{finditer, group, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_dec_after_tail_call",
    families: &["loop_dec_after_tail_call"],
    needs: &["source", "name"],
    order: 164,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    if !src.contains("!= -1") {
        return vec![];
    }

    let init_rx = re_m(r"^([ \t]*)([A-Za-z_][A-Za-z0-9_]*)[ \t]*=[ \t]*([^;\n]+?)[ \t]*-[ \t]*1;");
    let mut out = Vec::new();
    for m in finditer(&init_rx, source, 0, source.len()) {
        let ind: String = group(source, &m, 1).iter().collect();
        let var: String = group(source, &m, 2).iter().collect();
        let expr: String = group(source, &m, 3).iter().collect();
        let while_pat = format!("}} while ({var} != -1);");
        if !src.contains(&while_pat) {
            continue;
        }
        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        let prefix: String = source[..start].iter().collect();
        let suffix: String = source[end..].iter().collect();
        let mut next = format!("{prefix}{ind}{var} = {expr};\n{ind}{var}--;{suffix}");

        let dec_line = format!("{var} -= 1;\n");
        if let Some(dec_pos) = next.find(&dec_line) {
            if let Some(while_pos) = next[dec_pos..].find(&while_pat) {
                let abs_while = dec_pos + while_pos;
                let while_line_start = next[..abs_while].rfind('\n').map(|i| i + 1).unwrap_or(abs_while);
                // Remove dec_line from its original spot and place right before `} while (var != -1);`
                let line_start = next[..dec_pos].rfind('\n').map(|i| i + 1).unwrap_or(0);
                let dec_full = next[line_start..dec_pos + dec_line.len()].to_string();
                let mut moved = String::with_capacity(next.len());
                moved.push_str(&next[..line_start]);
                moved.push_str(&next[dec_pos + dec_line.len()..while_line_start]);
                moved.push_str(&dec_full);
                moved.push_str(&next[while_line_start..]);
                next = moved;
            }
        }
        if next != src {
            out.push((cs("loop_dec_after_tail_call"), cs(&next)));
            break;
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_dec_after_tail_call.variants" => {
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
    fn splits_init_and_sinks_dec_in_countdown_loop() {
        let src = cs("void f(void) {\n    var_s0 = n - 1;\n    do {\n        a();\n        var_s0 -= 1;\n        b();\n    } while (var_s0 != -1);\n}\n");
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let txt: String = res[0].1.iter().collect();
        assert!(txt.contains("var_s0 = n;\n    var_s0--;"));
        assert!(txt.contains("b();\n        var_s0 -= 1;\n    } while (var_s0 != -1);"));
    }
}
