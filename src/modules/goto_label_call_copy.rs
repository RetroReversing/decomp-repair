//! A `goto L;` whose label starts with one statement and then jumps on (`L: call(...); goto M;`, or falls into `M:`),
//! written at that site as the statement and `goto M;`.
//!
//! Several arms jumping to one shared label end in identical instructions, and jump2's cross-jumping merges their last
//! store into one copy; the target kept one arm's store in its own `j` delay slot because that arm had its own copy of
//! the label's call (a 771-instruction menu state machine, 775 -> 375). One child per `goto` site (at most `LIMIT`).
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "goto_label_call_copy",
    families: &["goto_label_call_copy"],
    needs: &["source", "name"],
    order: 432,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "goto_label_call_copy";
const LIMIT: usize = 12;

fn label_of(line: &str) -> Option<&str> {
    let t = line.trim();
    let l = t.strip_suffix(':')?;
    (!l.is_empty() && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && l != "default").then_some(l)
}

fn goto_of(line: &str) -> Option<&str> {
    line.trim().strip_prefix("goto ")?.strip_suffix(';').map(str::trim)
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    if !src.contains("goto ") {
        return vec![];
    }
    let lines: Vec<&str> = src.split('\n').collect();
    let next_real = |from: usize| (from..lines.len()).find(|&i| !lines[i].trim().is_empty());
    let mut out = vec![];
    for (li, line) in lines.iter().enumerate() {
        let Some(label) = label_of(line) else { continue };
        let Some(si) = next_real(li + 1) else { continue };
        let stmt = lines[si].trim();
        if !stmt.ends_with(';') || stmt.starts_with("goto ") || stmt.starts_with("return") || stmt.contains('{') {
            continue;
        }
        let Some(ni) = next_real(si + 1) else { continue };
        let target = match (goto_of(lines[ni]), label_of(lines[ni])) {
            (Some(m), _) | (None, Some(m)) => m.to_string(),
            _ => continue,
        };
        let sites: Vec<usize> = (0..lines.len()).filter(|&i| goto_of(lines[i]) == Some(label)).collect();
        if sites.len() < 2 {
            continue;
        }
        for &g in &sites {
            let indent: String = lines[g].chars().take_while(|c| c.is_whitespace()).collect();
            let mut text: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
            text[g] = format!("{indent}{stmt}\n{indent}goto {target};");
            out.push((cs(FAMILY), cs(&text.join("\n"))));
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_label_call_copy.variants" => {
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
    fn copies_the_call_into_each_site() {
        let src = cs("s32 f(s32 a)\n{\n  if (a)\n  {\n    x = 1;\n    goto block_126;\n  }\n  if (a > 2)\n    goto block_126;\n  return 1;\n  block_126:\n  anim(&D_1, 3);\n\n  goto block_128;\n  block_128:\n  sfx(10);\n  return 0;\n}\n");
        let v = variants(&src, &cs("f"));
        assert_eq!(v.len(), 2);
        let t: String = v[0].1.iter().collect();
        assert!(t.contains("    x = 1;\n    anim(&D_1, 3);\n    goto block_128;\n  }"));
        assert!(t.contains("    goto block_126;\n  return 1;"));
    }

    #[test]
    fn falls_into_the_next_label() {
        let src = cs("void f(s32 a)\n{\n  if (a) goto L1;\n  if (a > 1)\n    goto L1;\n  goto L1;\n  L1:\n  g();\n  L2:\n  h();\n}\n");
        let v = variants(&src, &cs("f"));
        let t: String = v[0].1.iter().collect();
        assert!(t.contains("    g();\n    goto L2;\n  goto L1;"));
    }
}
