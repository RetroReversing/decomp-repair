//! Rust-only repair: a block copy that keeps one word of its destination, written back as the struct assignment
//! between a save and a restore of that word through a `volatile` local.
//!
//! In an N64 game built with SN GCC 2.8.1 `-O2` (`-mfp64`), a 26-instruction function copied a 0x1C4-byte record
//! onto a destination that defaults to a global when NULL, keeping the destination's word at +4. GCC expands the
//! struct assignment into `movstrsi`: a loop moving 16 bytes per turn through `$a3`/`$t0`/`$t1`/`$t2` and a 4-byte
//! rest. The kept word sits in an 8-byte frame (`lw $v0, 4($a2); sw $v0, ($sp)` before the loop, `lw $v0, ($sp)`
//! after it): the original's local was `volatile` (a plain local stays in a register, 850). m2c and a search had
//! left the loop as a goto loop of word copies with fenced cursor steps, `sp0 = *((s32 *) (((s8 *) dst) + 4));`
//! before it and the store back after it (455); no spelling of the loop gives `movstrsi`'s registers.
//!
//! The two edits only pay off together, so the family offers, for a copy loop bounded by `end = src + N` and a
//! `S = *(s32 *) ((s8 *) D + K)` / `*(s32 *) ((s8 *) D + K) = S` pair around it:
//! 1. the whole body as `D`'s set-up (its parameter copy and NULL default), `volatile s32 S = <word K of D>;`,
//!    `*(__repair_blockT *) D = *(__repair_blockT *) SRC;` (T the loop's N plus the rest words after it), the store
//!    back and `return D;` (the one that matched: 455 -> 0);
//! 2. the same with a plain `s32` save.
//! `chunk_loop_struct_assign` and `block_move_struct_assign` handle copies with no kept word.
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "saved_word_block_copy",
    families: &["saved_word_block_copy"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "saved_word_block_copy";

type Text = Vec<char>;

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn parse_num(s: &str) -> Option<usize> {
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        usize::from_str_radix(h, 16).ok()
    } else {
        s.parse().ok()
    }
}

/// The identifier ending just before byte `end` of `s`.
fn ident_before(s: &str, end: usize) -> Option<String> {
    let b = &s[..end];
    let start = b.rfind(|c: char| !is_ident_char(c)).map(|i| i + 1).unwrap_or(0);
    let id = &b[start..];
    (!id.is_empty() && !id.starts_with(|c: char| c.is_ascii_digit())).then(|| id.to_string())
}

/// The identifier or number starting at byte `start` of `s`.
fn token_at(s: &str, start: usize) -> String {
    s[start..].chars().take_while(|c| is_ident_char(*c)).collect()
}

/// Every `*(s32 *) ((s8 *) BASE + K)` spelling of a word access, squashed, with its base and offset, in `s`.
fn word_accesses(s: &str) -> Vec<(usize, usize, String, usize)> {
    let mut out = vec![];
    for (pre, sep, post) in [
        ("*((s32*)(((s8*)", ")+", "))"),
        ("*((s32*)(((char*)", ")+", "))"),
        ("M2C_FIELD(", ",s32*,", ")"),
    ] {
        let mut at = 0;
        while let Some(i) = s[at..].find(pre).map(|i| i + at) {
            at = i + 1;
            let base_at = i + pre.len();
            let base = token_at(s, base_at);
            if base.is_empty() || !s[base_at + base.len()..].starts_with(sep) {
                continue;
            }
            let k_at = base_at + base.len() + sep.len();
            let k = token_at(s, k_at);
            let Some(off) = parse_num(&k) else { continue };
            if !s[k_at + k.len()..].starts_with(post) {
                continue;
            }
            out.push((i, k_at + k.len() + post.len(), base, off));
        }
    }
    out.sort();
    out
}

fn params(sig: &str) -> Vec<String> {
    let Some(open) = sig.find('(') else { return vec![] };
    let close = sig.rfind(')').unwrap_or(sig.len());
    sig[open + 1..close]
        .split(',')
        .filter_map(|p| {
            let p = p.trim();
            let end = p.rfind(is_ident_char)? + 1;
            ident_before(p, end)
        })
        .filter(|p| p != "void")
        .collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let src: String = source.iter().collect();
    let name: String = name.iter().collect();
    let Some(child) = rewrite(&src, &name) else { return vec![] };
    let mut out: Vec<(Text, Text)> = vec![];
    for t in child {
        let t = cs(&t);
        if t != source && !out.iter().any(|(_, x)| *x == t) {
            out.push((cs(FAMILY), t));
        }
    }
    out
}

fn rewrite(src: &str, name: &str) -> Option<Vec<String>> {
    // The function: its signature line and its body between the outer braces.
    let mut sig_at = None;
    let mut search = 0;
    while let Some(i) = src[search..].find(name).map(|i| i + search) {
        search = i + 1;
        let before_ok = i == 0 || !is_ident_char(src[..i].chars().last()?);
        let rest = src[i + name.len()..].trim_start();
        if before_ok && rest.starts_with('(') {
            let line_start = src[..i].rfind('\n').map(|n| n + 1).unwrap_or(0);
            let paren = src[i..].find(')')? + i;
            let brace = src[paren..].find('{')? + paren;
            if src[paren + 1..brace].trim().is_empty() {
                sig_at = Some((line_start, brace));
                break;
            }
        }
    }
    let (sig_start, brace) = sig_at?;
    let mut depth = 0;
    let mut close = None;
    for (i, c) in src[brace..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(brace + i);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close?;
    let sig = src[sig_start..brace].trim().to_string();
    let ps = params(&sig);
    let body = &src[brace + 1..close];
    let sq: String = body.chars().filter(|c| !c.is_whitespace()).collect();

    // The loop bound `END = CUR + N;` compared as `CUR != END`.
    let mut bound = None;
    for (i, _) in sq.match_indices("+0x") {
        let Some(cur) = ident_before(&sq, i) else { continue };
        let eq = i - cur.len();
        if eq == 0 || &sq[eq - 1..eq] != "=" {
            continue;
        }
        let Some(end) = ident_before(&sq, eq - 1) else { continue };
        let n = token_at(&sq, i + 1);
        let Some(n) = parse_num(&n) else { continue };
        let cmp = format!("{cur}!={end}");
        if let Some(c) = sq.find(&cmp) {
            if n >= 16 && n % 4 == 0 {
                bound = Some((cur, end, n, c + cmp.len()));
                break;
            }
        }
    }
    let (cur, _end, n, loop_end) = bound?;
    // The source the cursor starts from: a parameter, directly or through one copy.
    let from = if ps.contains(&cur) {
        cur.clone()
    } else {
        ps.iter().find(|p| sq.contains(&format!("{cur}={p};")))?.clone()
    };

    // The kept word: `S = word K of D;` before the loop and `word K of D = S;` after it.
    let acc = word_accesses(&sq);
    let mut kept = None;
    for (a0, a1, base, off) in &acc {
        if *a0 < 2 || &sq[a0 - 1..*a0] != "=" || *a1 > loop_end {
            continue;
        }
        let Some(save) = ident_before(&sq, a0 - 1) else { continue };
        if !sq[*a1..].starts_with(';') {
            continue;
        }
        let restore = acc.iter().find(|(b0, b1, b, o)| {
            *b0 > loop_end && b == base && o == off && sq[*b1..].starts_with(&format!("={save};"))
        });
        if restore.is_some() {
            kept = Some((save, base.clone(), *off));
            break;
        }
    }
    let (_save, kept_base, off) = kept?;
    // The kept word may be read and stored through a copy of the destination (`s32 *m = var_a2;` in a block): the
    // copy is the target's second pointer register (`move $a3, $a2`), so the children keep one.
    let mut held = false;
    let mut dst = kept_base.clone();
    if !ps.contains(&dst) && !ps.iter().any(|p| sq.contains(&format!("{dst}={p};"))) {
        let alias = format!("{dst}=");
        let mut found = None;
        for (i, _) in sq.match_indices(&alias) {
            if i > 0 && is_ident_char(sq[..i].chars().last()?) {
                continue;
            }
            let x = token_at(&sq, i + alias.len());
            if !x.is_empty() && sq[i + alias.len() + x.len()..].starts_with(';') && x != dst {
                found = Some(x);
                break;
            }
        }
        dst = found?;
        held = true;
    }
    if off % 4 != 0 {
        return None;
    }
    // Rest words copied after the loop: word stores whose value is read from the cursor.
    let tail = sq[loop_end..]
        .match_indices(&format!("=*((s32*){cur})"))
        .count()
        + acc.iter().filter(|(a0, _, b, _)| *a0 > loop_end && *b == cur && a0 > &1 && &sq[a0 - 1..*a0] == "=").count();
    let size = n + 4 * tail;

    // D's set-up: its parameter copy and a NULL default.
    let mut setup = vec![];
    let dst_param = if ps.contains(&dst) {
        None
    } else {
        Some(ps.iter().find(|p| sq.contains(&format!("{dst}={p};")))?.clone())
    };
    let decl = if dst_param.is_some() {
        let line = body.lines().map(str::trim).find(|l| {
            l.ends_with(';') && !l.contains('=') && !l.contains('(') && {
                let end = l.len() - 1;
                ident_before(l, end).as_deref() == Some(dst.as_str())
            }
        })?;
        Some(line.to_string())
    } else {
        None
    };
    if let Some(p) = &dst_param {
        setup.push(format!("  {dst} = {p};"));
    }
    for null in ["NULL", "0"] {
        let head = format!("if({dst}=={null})");
        if let Some(i) = sq.find(&head) {
            let rest = &sq[i + head.len()..];
            let rest = rest.strip_prefix('{').unwrap_or(rest);
            // `D = &X;`, or `D = X;` for an array symbol: keep the source's spelling.
            for amp in ["&", ""] {
                if let Some(r) = rest.strip_prefix(&format!("{dst}={amp}")) {
                    let sym = token_at(r, 0);
                    if !sym.is_empty() && r[sym.len()..].starts_with(';') {
                        setup.push(format!("  if ({dst} == {null})\n  {{\n    {dst} = {amp}{sym};\n  }}"));
                        break;
                    }
                }
            }
            break;
        }
    }
    let returns = sq.contains(&format!("return{dst};"));
    let keep = "__repair_keep";
    let rec = format!("__repair_block{size}");
    let head_text = &src[..sig_start];
    let tail_text = &src[close + 1..];
    let mut out = vec![];
    // Children: (volatile save, through the destination), (plain, destination), then with a second pointer
    // `__repair_keep = D;` carrying the save, the copy and the store back (offered always; required when the
    // search's source already held one).
    let kinds: Vec<(&str, bool)> = if held {
        vec![("volatile s32", true), ("s32", true), ("volatile s32", false), ("s32", false)]
    } else {
        vec![("volatile s32", false), ("s32", false), ("volatile s32", true), ("s32", true)]
    };
    for (vol, via) in kinds {
        let ptr = if via { keep } else { dst.as_str() };
        let word = format!("*((s32 *) (((s8 *) {ptr}) + {off}))");
        let mut t = String::new();
        t.push_str(head_text);
        if !src.contains(&format!("}} {rec};")) {
            t.push_str(&format!("typedef struct {{ s32 w[0x{:X}]; }} {rec};\n", size / 4));
        }
        t.push_str(&sig);
        t.push_str("\n{\n");
        t.push_str(&format!("  {vol} __repair_saved;\n"));
        if let Some(d) = &decl {
            t.push_str(&format!("  {d}\n"));
        }
        if via {
            t.push_str(&format!("  s8 *{keep};\n"));
        }
        for s in &setup {
            t.push_str(s);
            t.push('\n');
        }
        if via {
            t.push_str(&format!("  {keep} = (s8 *) {dst};\n"));
        }
        t.push_str(&format!("  __repair_saved = {word};\n"));
        t.push_str(&format!("  *({rec} *) {ptr} = *({rec} *) {from};\n"));
        t.push_str(&format!("  {word} = __repair_saved;\n"));
        if returns {
            t.push_str(&format!("  return {dst};\n"));
        }
        t.push('}');
        t.push_str(tail_text);
        out.push(t);
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "saved_word_block_copy.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        n if n.starts_with("saved_word_block_copy.") => Some("ni".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The saved best of the 26-instruction function (SN GCC 2.8.1), search scaffolding and all.
    const SRC: &str = "extern s32 D_8007F218;
s32 *func_800118B8(s32 arg0, s32 *arg1, s32 *arg2)
{
  s32 __repair_store_0;
  s32 __repair_store_1;
  volatile int __repair_store_3;
  s32 sp0;
  char *var_a1;
  s32 *var_a2;
  char *var_v1;
  s32 temp_a0;
  do { var_a1 = arg1; } while (0);
  var_a2 = arg2;
  if (var_a2 == NULL)
  {
    var_a2 = &D_8007F218;
  }
  do { temp_a0 = var_a1 + 0x1C0; } while (0);
  do
  {
    var_v1 = var_a2;
  }
  while (0);
  sp0 = *((s32 *) (((s8 *) var_a2) + 4));
  loop_0: {
    *((s32 *) (((s8 *) var_v1) + 0)) = *((s32 *) (((s8 *) var_a1) + 0));
    __repair_store_1 = (s32) (*((s32 *) (((s8 *) var_a1) + 0xC)));
    __repair_store_0 = (s32) (*((s32 *) (((s8 *) var_a1) + 8)));
    __repair_store_3 = (s32) (*((s32 *) (((s8 *) var_a1) + 4)));
    *((s32 *) (((s8 *) var_v1) + 0xC)) = __repair_store_1;
    *((s32 *) (((s8 *) var_v1) + 8)) = __repair_store_0;
    *((s32 *) (((s8 *) var_v1) + 4)) = __repair_store_3;
    do { var_a1 += 0x10; } while (0);
    do { do { var_v1 += 0x10; } while (0); } while (0);
  } if (var_a1 != temp_a0) { goto loop_0; }
  *((s32 *) var_v1) = *((s32 *) var_a1);
  do
  {
    *((s32 *) (((s8 *) var_a2) + 4)) = sp0;
  }
  while (0);
  return var_a2;
}
";

    #[test]
    fn volatile_saved_word_around_struct_copy() {
        let v = variants(&cs(SRC), &cs("func_800118B8"));
        assert_eq!(v.len(), 4);
        let first: String = v[0].1.iter().collect();
        assert!(first.contains("typedef struct { s32 w[0x71]; } __repair_block452;"));
        assert!(first.contains("  volatile s32 __repair_saved;\n  s32 *var_a2;\n  var_a2 = arg2;\n  if (var_a2 == NULL)"));
        assert!(first.contains("    var_a2 = &D_8007F218;"));
        assert!(first.contains("  __repair_saved = *((s32 *) (((s8 *) var_a2) + 4));\n  *(__repair_block452 *) var_a2 = *(__repair_block452 *) arg1;\n  *((s32 *) (((s8 *) var_a2) + 4)) = __repair_saved;\n  return var_a2;\n}"));
        assert!(first.starts_with("extern s32 D_8007F218;\n"));
        let second: String = v[1].1.iter().collect();
        assert!(second.contains("  s32 __repair_saved;"));
        assert!(!second.contains("volatile"));
        assert!(v.iter().all(|(f, _)| f.iter().collect::<String>() == FAMILY));
    }

    #[test]
    fn nothing_without_a_kept_word() {
        let src = SRC.replace("  sp0 = *((s32 *) (((s8 *) var_a2) + 4));\n", "");
        assert!(variants(&cs(&src), &cs("func_800118B8")).is_empty());
        assert!(variants(&cs("void f(void) {\n    g();\n}\n"), &cs("f")).is_empty());
    }

    // A 25-instruction function (SN GCC 2.8.1) copying a 0xA0-byte record: m2c's `(char *)` casts, and the kept word
    // read and stored back through a block's copy `m` of the destination, which the match keeps as `$a3`.
    const HELD: &str = r#"extern char D_80089110[];
s32 *func_80022B80(s32 arg0, void *arg1, s32 *arg2)
{
  s32 __repair_store_0;
  volatile
  s32 sp0;
  s32 *var_a2;
  char *var_v1;
  s32 temp_a0;
  void *var_a1;
  s32 temp_copy;
  var_a1 = arg1;
  var_a2 = arg2;
  if (var_a2 == NULL)
  {
    var_a2 = D_80089110;
  }
  temp_a0 = var_a1 + 0xA0;
  { s32 *m = var_a2;
  var_v1 = m;
 do { sp0 = *((s32 *) (((char *) m) + 4)); loop_goto_1: {
   unsigned long __repair_store_1; __repair_store_1 = (s32) (*((s32 *) (((char *) var_a1) + 4))); __repair_store_0 = (s32) (*((s32 *) (((char *) var_a1) + 0))); *((s32 *) (((char *) var_v1) + 0)) = __repair_store_0; __repair_store_0 = (s32) (*((s32 *) (((char *) var_a1) + 0xC))); *((s32 *) (((char *) var_v1) + 8)) = (s32) (*((s32 *) (((char *) var_a1) + 8))); *((s32 *) (((char *) var_v1) + 4)) = __repair_store_1; *((s32 *) (((char *) var_v1) + 0xC)) = __repair_store_0; do { var_a1 += 0x10; var_v1 += 0x10; } while (0); } if (var_a1 != temp_a0) { goto loop_goto_1; } } while (0);
  *((s32 *) (((char *) m) + 4)) = sp0;
  }
  return var_a2;
}
"#;

    #[test]
    fn kept_word_through_a_held_copy_of_the_destination() {
        let v = variants(&cs(HELD), &cs("func_80022B80"));
        assert_eq!(v.len(), 4);
        let first: String = v[0].1.iter().collect();
        assert!(first.contains("typedef struct { s32 w[0x28]; } __repair_block160;"));
        assert!(first.contains("  volatile s32 __repair_saved;\n  s32 *var_a2;\n  s8 *__repair_keep;\n  var_a2 = arg2;\n  if (var_a2 == NULL)"));
        assert!(first.contains("  __repair_keep = (s8 *) var_a2;\n  __repair_saved = *((s32 *) (((s8 *) __repair_keep) + 4));\n  *(__repair_block160 *) __repair_keep = *(__repair_block160 *) arg1;\n  *((s32 *) (((s8 *) __repair_keep) + 4)) = __repair_saved;\n  return var_a2;\n}"));
        let third: String = v[2].1.iter().collect();
        assert!(!third.contains("__repair_keep"));
    }
}
