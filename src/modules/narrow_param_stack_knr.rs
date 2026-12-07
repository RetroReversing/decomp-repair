//! narrow_param_stack_knr: a function whose narrow parameter the target stores to the stack at entry and reads back
//! where it is used (`sh $a1, 0x26($sp)` ... `lhu $t0, 0x26($sp)`), written with an old-style (K&R) definition.
//!
//! An unprototyped definition receives a `u16`/`s16`/`u8`/`s8` parameter as the promoted `int` and converts it into a
//! home of its own; SN64 GCC 2.7.2 at `-O1` gave that home a stack slot (allocated after the other frame objects) and
//! read it back at each use, into a register of its own (the user-variable read is not tied to the conversion's
//! destination by local-alloc, so it lands in `$t0`, not the argument register). Decompiled sources imitate the store
//! with a `volatile struct { u16 padding[3]; u16 x; ... } saved; saved.x = arg1;`, which gets the slot but loads the
//! value straight into the argument register. On a 775-instruction results-menu drawer (`-G0 -mips3 -O1`) the K&R
//! definition gave the target's `lhu $t0` (10 -> 2; the last rows were the frame, closed by the other locals).
//! Hypothesis from the lreg dumps; SN's 2.7.2 source is not published.
//!
//! Children: the volatile stand-in removed (its store dropped, its member read as the parameter) with the definition
//! made old-style; the old-style definition alone; then each of those with `guard_counter_compare`'s rewrite as well
//! (on the drawer the definition alone was worse, 10 -> 22 frame rows, and exact only with the guard: 10 -> 0).
use super::{cs, RustRepairMeta};

const FAMILY: &str = "narrow_param_stack_knr";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 173,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const NARROW: &[&str] = &["u8", "s8", "u16", "s16", "char", "short", "unsigned char", "unsigned short", "signed char"];

fn ok(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The parameters of `text[open+1..close]` as (type, name); `None` for anything but plain `TYPE name` parameters.
fn params(list: &str) -> Option<Vec<(String, String)>> {
    let mut out = vec![];
    for p in list.split(',') {
        let p = p.trim();
        if p.is_empty() || p == "void" || p.contains(['(', '[', '.']) {
            return None;
        }
        let name: String = p.chars().rev().take_while(|&c| ok(c)).collect::<Vec<_>>().into_iter().rev().collect();
        let ty = p[..p.len() - name.len()].trim().to_string();
        if name.is_empty() || ty.is_empty() || name.chars().next().unwrap().is_ascii_digit() {
            return None;
        }
        out.push((ty, name));
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

fn mentions(s: &str, w: &str) -> Vec<usize> {
    let mut out = vec![];
    let mut from = 0;
    while let Some(p) = s[from..].find(w) {
        let at = from + p;
        let before = s[..at].chars().next_back();
        let after = s[at + w.len()..].chars().next();
        if !before.is_some_and(ok) && !after.is_some_and(ok) {
            out.push(at);
        }
        from = at + w.len();
    }
    out
}

/// `(family, child)`: see the module comment.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    let name: String = name.iter().collect();
    let mut out = vec![];
    // the definition: `name(` .. `)` followed by `{`
    let mut def = None;
    for at in mentions(&text, &name) {
        let rest = &text[at + name.len()..];
        if !rest.trim_start().starts_with('(') {
            continue;
        }
        let open = at + name.len() + (rest.len() - rest.trim_start().len());
        let Some(close) = text[open..].find(')').map(|p| open + p) else { continue };
        if text[close + 1..].trim_start().starts_with('{') {
            def = Some((open, close));
            break;
        }
    }
    let Some((open, close)) = def else { return out };
    let Some(ps) = params(&text[open + 1..close]) else { return out };
    if !ps.iter().any(|(t, _)| NARROW.contains(&t.as_str())) {
        return out;
    }
    let knr = |body: &str| -> String {
        let names: Vec<&str> = ps.iter().map(|(_, n)| n.as_str()).collect();
        let decls: String = ps.iter().map(|(t, n)| format!("  {t} {n};\n")).collect();
        let head = format!("({})\n{}", names.join(", "), decls.trim_end_matches('\n'));
        let after = &body[close + 1..];
        format!("{}{}{}", &body[..open], head, if after.starts_with('\n') { after.to_string() } else { format!("\n{}", after.trim_start()) })
    };
    // the volatile stand-in: `volatile struct { .. } NAME;` and `NAME.FIELD = PARAM;` for a narrow PARAM
    let body_start = text[close..].find('{').map(|p| close + p).unwrap_or(text.len());
    let mut stand_in = None;
    if let Some(v) = text[body_start..].find("volatile struct").map(|p| body_start + p) {
        if let Some(lb) = text[v..].find('{').map(|p| v + p) {
            if let Some(rb) = text[lb..].find('}').map(|p| lb + p) {
                if let Some(semi) = text[rb..].find(';').map(|p| rb + p) {
                    let var = text[rb + 1..semi].trim().to_string();
                    if !var.is_empty() && var.chars().all(ok) && !text[lb + 1..rb].contains('{') {
                        for (ty, pn) in &ps {
                            if !NARROW.contains(&ty.as_str()) {
                                continue;
                            }
                            // `var.FIELD = pn;`
                            for at in mentions(&text[semi..], &var).into_iter().map(|a| a + semi) {
                                let line_end = text[at..].find('\n').map_or(text.len(), |p| at + p);
                                let stmt = text[at..line_end].trim();
                                if let Some(field) = stmt
                                    .strip_prefix(&format!("{var}."))
                                    .and_then(|r| r.strip_suffix(&format!(" = {pn};")))
                                {
                                    if field.chars().all(ok) {
                                        let line_start = text[..at].rfind('\n').map_or(0, |p| p + 1);
                                        stand_in = Some((v, semi + 1, line_start, line_end + 1, var.clone(), field.to_string(), pn.clone()));
                                    }
                                }
                                if stand_in.is_some() {
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    if let Some((v0, v1, s0, s1, var, field, pn)) = stand_in {
        let member = format!("{var}.{field}");
        // every other use of the struct must be a read of that member
        let rest_uses = mentions(&text[s1..], &var).len();
        let member_reads = text[s1..].matches(&member).count();
        if rest_uses == member_reads {
            let decl_start = text[..v0].rfind('\n').map_or(0, |p| p + 1);
            let decl_end = if text[v1..].starts_with('\n') { v1 + 1 } else { v1 };
            let mut body = String::new();
            body.push_str(&text[..decl_start]);
            body.push_str(&text[decl_end..s0]);
            body.push_str(&text[s1..].replace(&member, &pn));
            out.push((cs(FAMILY), cs(&knr(&body))));
        }
    }
    out.push((cs(FAMILY), cs(&knr(&text))));
    // The frame slot only lines up once the loop guard leaves its own slot too: each child again with
    // `guard_counter_compare` applied, as one child (each alone was worse on the function that taught this).
    let firsts: Vec<Vec<char>> = out.iter().map(|(_, t)| t.clone()).collect();
    for t in firsts {
        for (_, both) in super::guard_counter_compare::variants(&t, &cs(&name)) {
            out.push((cs(FAMILY), both));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_param_stack_knr.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn replaces_the_volatile_stand_in_with_an_old_style_definition() {
        let src = "s32 g(void);\nvoid f(s32 arg0, u16 arg1, s32 arg2)\n{\n  volatile struct \n  {\n    u16 padding[3];\n    u16 x;\n    u32 end;\n  } saved;\n  s32 i;\n  saved.x = arg1;\n  i = arg2;\n  h(p, (s16) saved.x, 0);\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 2, "{out:#?}");
        let guarded = run("void f(s32 n, u8 b)\n{\n  i = 0;\n  if (n > 0)\n  {\n    do { g(b); i++; } while (i < n);\n  }\n}\n");
        assert_eq!(guarded.len(), 2, "{guarded:#?}");
        assert!(guarded[1].starts_with("void f(n, b)\n  s32 n;\n  u8 b;\n{\n  i = 0;\n  if (i < n)\n"), "{}", guarded[1]);
        assert_eq!(
            out[0],
            "s32 g(void);\nvoid f(arg0, arg1, arg2)\n  s32 arg0;\n  u16 arg1;\n  s32 arg2;\n{\n  s32 i;\n  i = arg2;\n  h(p, (s16) arg1, 0);\n}\n"
        );
        assert!(out[1].starts_with("s32 g(void);\nvoid f(arg0, arg1, arg2)\n  s32 arg0;\n  u16 arg1;\n  s32 arg2;\n{\n  volatile struct"), "{}", out[1]);
    }

    #[test]
    fn needs_a_narrow_parameter_and_plain_parameters() {
        assert!(run("void f(s32 a, s32 b)\n{\n  g(a, b);\n}\n").is_empty());
        assert!(run("void f(void)\n{\n}\n").is_empty());
        assert!(run("void f(u16 *a, s32 (*cb)(void))\n{\n}\n").is_empty());
        assert_eq!(run("void f(s32 a, u8 b)\n{\n  g(a, b);\n}\n"), vec!["void f(a, b)\n  s32 a;\n  u8 b;\n{\n  g(a, b);\n}\n".to_string()]);
    }

    #[test]
    fn keeps_the_stand_in_when_it_is_used_otherwise() {
        let src = "void f(u16 arg1)\n{\n  volatile struct \n  {\n    u16 x;\n    u16 y;\n  } saved;\n  saved.x = arg1;\n  saved.y = 2;\n  g(saved.x);\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 1, "{out:#?}");
        assert!(out[0].contains("saved.y = 2;"));
    }
}
