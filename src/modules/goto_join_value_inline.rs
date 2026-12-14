//! goto_join_value_inline: m2c's shared switch-arm tail reached by `goto` after the arm parked its values in join
//! locals, written back as the tail itself in each arm with those values in place.
//!
//! ```text
//!     case 1:                                  case 1:
//!         if (i != 0) {                            if (i != 0) {
//!             join_arg = arg0;                         f(arg0, *(i + tab_a), 1);
//!             p = tab_a;                 ->            g(arg0);
//!             goto shared;                             break;
//!         }                                        }
//!         break;                                   break;
//!     ...                                      ...
//!     shared:
//!         f(join_arg, *(i + p), 1);
//!         g(arg0);
//!         break;
//! ```
//!
//! gcc's cross-jumping merges the copies again, so the shared tail stays one block; what changes is that each arm's
//! table address is a constant at its use instead of a register copied into a join local, which moves the address
//! build next to the load. `goto_arm_tail_inline` copies the tail but keeps the join locals (a bowling game's menu
//! handler: 510 with the locals, 0 with the values; it needs `signed_pow2_mod_collapse` on the other arms first, so
//! each child is also offered with that family's remainders applied: one combined child).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "goto_join_value_inline",
    families: &["goto_join_value_inline"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "goto_join_value_inline";

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// Replace whole-word `name` in `text` with `value`.
fn substitute(text: &str, name: &str, value: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let word = re(&format!(r"\b{name}\b"));
    let hits = finditer(&word, &chars, 0, chars.len());
    let edits: Vec<Edit> = hits.iter().map(|h| (h[0].unwrap(), h[1].unwrap(), cs(value))).collect();
    st(&edit(&chars, &edits))
}

/// One child per label whose every `goto` can take the tail with its arm's values.
fn inline_once(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let label_re = re_m(&format!(r"(?:^|(?<=[;{{}}]))\s*({IDENT})\s*:(?!:)"));
    // The tail: plain statements (no braces, labels, cases or jumps) up to the first `break;`.
    let tail_re = re(r"[^{}:]*?\bbreak\s*;");
    let bad_tail = re(r"\b(?:goto|return|case|default|continue|if|for|while|do|switch)\b");
    let assign_re = re(&format!(r"({IDENT})\s*=\s*(&?\s*{IDENT}|0x[0-9a-fA-F]+|-?[0-9]+)\s*;\s*$"));
    let mut out = vec![];
    for label in finditer(&label_re, clean, part.opening + 1, part.end) {
        let (ls, le) = (label[0].unwrap(), label[1].unwrap());
        let lname = st(group(clean, &label, 1));
        if lname == "default" || lname == "case" {
            continue;
        }
        let Some(tail) = tail_re.match_at(clean, le) else { continue };
        let te = tail[1].unwrap();
        if bad_tail.search(&clean[le..te], 0).is_some() {
            continue;
        }
        let tail_text = st(super::csource::strip(&source[le..te]));
        let gotos = finditer(&re(&format!(r"\bgoto\s+{lname}\s*;")), clean, part.opening, part.end);
        if gotos.is_empty() {
            continue;
        }
        let mut edits: Vec<Edit> = vec![];
        let mut joined: Vec<String> = vec![];
        let mut ok = true;
        for g in &gotos {
            let (gs, ge) = (g[0].unwrap(), g[1].unwrap());
            // The simple assignments just before the goto, in its own block.
            let mut start = gs;
            let mut values: Vec<(String, String)> = vec![];
            loop {
                let Some(a) = assign_re.search(&clean[part.opening + 1..start], 0) else { break };
                let a_start = part.opening + 1 + a[0].unwrap();
                let before = &clean[part.opening + 1..a_start];
                let prev = before.iter().rev().find(|c| !c.is_whitespace());
                if !matches!(prev, Some(';') | Some('{') | Some('}')) {
                    break;
                }
                let var = st(group(&clean[part.opening + 1..start], &a, 1));
                let val = st(group(&clean[part.opening + 1..start], &a, 2));
                if values.iter().any(|(v, _)| *v == var) {
                    break;
                }
                values.insert(0, (var, val));
                start = a_start;
            }
            let mut body = tail_text.clone();
            let mut used = false;
            for (var, val) in &values {
                if re(&format!(r"\b{var}\b")).search(&body.chars().collect::<Vec<_>>(), 0).is_some() {
                    used = true;
                }
                body = substitute(&body, var, val);
            }
            if !used {
                ok = false;
                break;
            }
            for (var, _) in &values {
                if !joined.contains(var) {
                    joined.push(var.clone());
                }
            }
            edits.push((start, ge, cs(&body)));
        }
        if !ok {
            continue;
        }
        // The join locals must be read only by the tail: every other appearance is one of the assignments removed.
        let mut faithful = true;
        for var in &joined {
            let word = re(&format!(r"\b{var}\b"));
            let all = finditer(&word, clean, part.opening, part.end);
            let in_tail = finditer(&word, clean, le, te).len();
            let in_edits: usize = edits.iter().map(|(a, b, _)| finditer(&word, clean, *a, *b).len()).sum();
            let decls = super::signed_pow2_mod_collapse::declared(clean, var, part.opening, part.end);
            if all.len() != in_tail + in_edits + decls {
                faithful = false;
            }
        }
        if !faithful {
            continue;
        }
        edits.push((ls, te, cs("")));
        out.push(edit(source, &edits));
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut out: Vec<(Text, Text)> = vec![];
    let mut push = |cand: Text, out: &mut Vec<(Text, Text)>| {
        if cand != source && out.iter().all(|(_, t)| *t != cand) {
            out.push((cs(FAMILY), cand));
        }
    };
    for child in inline_once(source, name) {
        push(child.clone(), &mut out);
        // Combined child: the remainders the other arms spell out, collapsed too (each alone moves little).
        let mut current = child;
        for _ in 0..4 {
            let Some(next) = super::signed_pow2_mod_collapse::mask_variants(&current, name).into_iter().next() else { break };
            current = next;
        }
        push(current, &mut out);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_join_value_inline.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, t)| st(t)).collect()
    }

    const SRC: &str = "s32 f(void *arg0, s32 k) {\n    s32 i;\n    u8 *p;\n    void *join_arg;\n    switch (k) {\n    case 1:\n        i = *(s32 *)arg0;\n        if (i != 0) {\n            join_arg = arg0;\n            p = tab_a;\n            goto block_6;\n        }\n        break;\n    case 2:\n        i = *(s32 *)arg0;\n        if (i != 0) {\n            join_arg = arg0;\n            p = tab_b;\n            goto block_6;\n        }\n        break;\n    block_6:\n        g(join_arg, *(i + p), 1);\n        h(arg0);\n        break;\n    case 3:\n        h(arg0);\n        break;\n    }\n    return 0;\n}\n";

    #[test]
    fn inlines_tail_with_join_values() {
        let t = texts(SRC);
        assert!(!t.is_empty());
        let c = &t[0];
        assert!(c.contains("g(arg0, *(i + tab_a), 1);"), "{c}");
        assert!(c.contains("g(arg0, *(i + tab_b), 1);"), "{c}");
        assert!(!c.contains("block_6") && !c.contains("join_arg =") && !c.contains("p = tab"), "{c}");
    }

    #[test]
    fn join_local_read_elsewhere_is_left() {
        let src = SRC.replace("        h(arg0);\n        break;\n    }", "        h(p);\n        break;\n    }");
        assert!(texts(&src).is_empty());
    }

    #[test]
    fn combined_child_collapses_remainders() {
        let src = SRC.replace(
            "    case 3:\n        h(arg0);\n",
            "    case 3:\n        t = *(u8 *)arg0;\n        b = t;\n        b += 1;\n        a = b;\n        if (b < 0) {\n            a = t;\n            a += 4;\n        }\n        h(*((b - (a & 0x1FC)) + tab_c));\n",
        );
        let t = texts(&src);
        assert!(t.iter().any(|c| c.contains("h(tab_c[(t + 1) % 4]);") && !c.contains("block_6")), "{t:?}");
    }
}
