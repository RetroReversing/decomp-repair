//! assignment_use_sink: a local's assignment moved down a run of straight-line statements towards its first use, one
//! child per position (`a = b << 8; x = ...; f(...); g(...); use(a);` with `a = b << 8;` before `g`, before `use`, ...).
//!
//! GCC 2.x gives saved registers in order of `floor_log2(refs) * refs / live_length`, and a value's live length starts
//! at its assignment (as sched1 leaves it). An initialiser written several statements above its first use, with calls
//! or display-list commands in between, is live across all of them and ranks below variables the target gave lower
//! registers. A 1071-instruction text-strip renderer (SN GCC 2.7.2 `-G0 -mips3 -O2`) set a loop's fixed-point alpha
//! (`alpha = a0 << 8;`) with the other channels, six display-list commands above the loop set-up: moved below the
//! fifth command its priority rose past its neighbours' and the registers of three variables came right (1097 -> 782).
//! Right before the use was worse (1097 again), so every position is offered and the judge chooses. No family moved an
//! assignment by more than one statement, or across more than one call (`statement_sink_past_call`).
//!
//! Only a plain `local = expr;` whose operands are locals nobody takes the address of (so a call in between cannot
//! change them), with no call, increment or assignment in `expr`; the statements it passes are single statements with
//! no label, `goto`, block or control keyword, that neither name the local nor write an operand.
use super::arm_block_support::{brace_pairs, statements};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{re, re_m, slice, slice_from, Edit};
use super::wave3_m_util::{find_ch, grp, rfind_ch, strip};
use super::{cs, escape, RustRepairMeta};

/// A parenthesised type: a built-in or capitalised name, or any name with a star.
const CAST: &str = r"\(\s*(?:(?:unsigned|signed|const|volatile|struct)\s+)*(?:(?:s8|u8|s16|u16|s32|u32|s64|u64|f32|f64|int|char|short|long|void|float|double|[A-Z]\w*)(?:\s*\*)*|[A-Za-z_]\w*(?:\s*\*)+)\s*\)";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "assignment_use_sink",
    families: &["assignment_use_sink"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

const FAMILY: &str = "assignment_use_sink";
const LIMIT: usize = 24;
const PER: usize = 8;
const KEYWORDS: &[&str] = &["if", "else", "for", "while", "do", "switch", "case", "default", "return", "goto", "break", "continue"];

fn esc(t: &str) -> String {
    escape(&cs(t)).iter().collect()
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn mentions(text: &str, name: &str) -> bool {
    re(&format!(r"(?<![\w.>]){}\b", esc(name))).search(&cs(text), 0).is_some()
}

fn writes(text: &str, name: &str) -> bool {
    let v = esc(name);
    re(&format!(r"(?<![\w.>])(?:\+\+|--)\s*{v}\b|(?<![\w.>]){v}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))")).search(&cs(text), 0).is_some()
}

/// A local of the function (declared in its body, or a parameter), its address never taken.
fn plain_local(head: &str, body: &str, name: &str) -> bool {
    let v = esc(name);
    let declared = re_m(&format!(r"^[ \t]*(?:(?:register|const|volatile|signed|unsigned)\s+)*{IDENT}[\s*]+(?:[^;=(]*,\s*\**\s*)?{v}\s*[;,=\[]"));
    let parameter = re(&format!(r"[(,]\s*(?:const\s+)?(?:(?:signed|unsigned)\s+)?{IDENT}[\s*]+{v}\s*[,)]"));
    (declared.search(&cs(body), 0).is_some() || parameter.search(&cs(head), 0).is_some())
        && re(&format!(r"(?&)\s*{v}\b")).search(&cs(body), 0).is_none()
}

/// A statement the assignment may move past: one line of code, no block, label, jump or control keyword.
fn passable(text: &str) -> bool {
    let t = text.trim();
    if t.contains('{') || t.contains('}') || !t.ends_with(';') {
        return false;
    }
    if re(r"^[A-Za-z_]\w*\s*:(?!:)").search(&cs(t), 0).is_some() {
        return false;
    }
    !re(&format!(r"\b(?:{})\b", KEYWORDS.join("|"))).search(&cs(t), 0).is_some()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    if clean.len() != source.len() {
        return vec![];
    }
    let body = st(part.body());
    let before = st(&clean[..part.opening]);
    let head = before[before.rfind(|c| c == ';' || c == '}').map_or(0, |k| k + 1)..].to_string();
    let Some(pairs) = brace_pairs(clean, part.opening as isize, part.end as isize) else { return vec![] };
    let mut blocks = vec![(part.opening, part.end - 1)];
    let mut inner: Vec<(usize, usize)> = pairs.unwrap_or_default().into_iter().filter(|p| p.0 != part.opening).collect();
    inner.sort();
    blocks.extend(inner);
    let assign = re(&format!(r"\A\s*({IDENT})\s*=(?!=)\s*([^;{{}}]+?)\s*;\s*\Z"));
    let operand = re(&format!(r"(?<![\w.>])({IDENT})\b(?!\s*\()"));
    let mut out: Vec<(Text, Text)> = vec![];
    for (opening, closing) in blocks {
        let Some(spans) = statements(clean, opening as isize + 1, closing as isize) else { continue };
        for (index, &(start, end)) in spans.iter().enumerate() {
            let text0 = slice(clean, start, end);
            let Some(hit) = assign.match_at(text0, 0) else { continue };
            let local = st(grp(text0, &hit, 1).unwrap());
            let value = st(grp(text0, &hit, 2).unwrap());
            if KEYWORDS.contains(&local.as_str()) || !plain_local(&head, &body, &local) {
                continue;
            }
            // no call, increment or assignment in the value, and every operand a plain local
            // a cast is neither a call (`(void *) ((n) + a)`) nor an operand
            let uncast = super::csource::sub(&re(CAST), &cs(&value), &cs(" "));
            if re(r"[\w)]\s*\(|\+\+|--|(?<![=!<>])=(?!=)").search(&uncast, 0).is_some() {
                continue;
            }
            let operands: Vec<String> = operand.find_all(&uncast).iter().map(|m| st(grp(&uncast, m, 1).unwrap())).collect();
            if operands.iter().any(|o| o == &local || !plain_local(&head, &body, o)) {
                continue;
            }
            // the first later statement that names the local, with only passable statements before it
            let mut first_use = None;
            for later in index + 1..spans.len() {
                let text = st(slice(clean, spans[later].0, spans[later].1));
                if mentions(&text, &local) {
                    first_use = Some(later);
                    break;
                }
                if !passable(&text) || operands.iter().any(|o| writes(&text, o)) {
                    break;
                }
            }
            let Some(use_at) = first_use else { continue };
            if use_at < index + 2 {
                continue;
            }
            let line = rfind_ch(source, '\n', 0, start).map_or(0, |p| p + 1);
            let stop = find_ch(source, '\n', end, source.len()).map_or(source.len(), |p| p + 1);
            let whole = strip(slice(source, line, start)).is_empty() && strip(slice(source, end, stop)).is_empty();
            let removal: Edit = if whole { (line, stop, vec![]) } else { (start, end, vec![]) };
            let mut made = 0;
            // nearest the use first: the position just before it, then one statement higher, ...
            for target in (index + 2..=use_at).rev() {
                let target_line = rfind_ch(source, '\n', 0, spans[target].0).map_or(0, |p| p + 1);
                let indent: Text = slice_from(source, target_line).iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
                let mut moved: Text = strip(slice(source, start, end)).to_vec();
                moved.push('\n');
                moved.extend(indent);
                let result = edit(source, &[removal.clone(), (spans[target].0, spans[target].0, moved)]);
                if result != source && !out.iter().any(|(_, r)| *r == result) {
                    out.push((cs(FAMILY), result));
                    made += 1;
                }
                if made >= PER || out.len() >= LIMIT {
                    break;
                }
            }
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
        "assignment_use_sink.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const SRC: &str = "void f(s32 a0, s32 r0) {\n    s32 border;\n    s32 alpha;\n    border = r0 << 8;\n    alpha = a0 << 8;\n    gCmd(gfx++, 1, 0);\n    gCmd(gfx++, 2, 0);\n    rg = border / 256;\n    ba = alpha / 256;\n}\n";

    #[test]
    fn every_position_down_to_the_first_use() {
        let k = kids(SRC);
        let has = |t: &str| k.iter().any(|c| c.contains(t));
        // alpha: before `ba` (its use), before `rg`, before the second command
        assert!(has("    rg = border / 256;\n    alpha = a0 << 8;\n    ba = alpha / 256;\n"), "{k:?}");
        assert!(has("    gCmd(gfx++, 2, 0);\n    alpha = a0 << 8;\n    rg = border / 256;\n"), "{k:?}");
        assert!(has("    gCmd(gfx++, 1, 0);\n    alpha = a0 << 8;\n    gCmd(gfx++, 2, 0);\n"), "{k:?}");
        // border: down to just before `rg`, and the nearest position first
        assert!(has("    alpha = a0 << 8;\n    gCmd(gfx++, 1, 0);\n    gCmd(gfx++, 2, 0);\n    border = r0 << 8;\n    rg = border / 256;\n"), "{k:?}");
        assert!(k[0].contains("    border = r0 << 8;\n    rg = border / 256;\n"), "{}", k[0]);
        assert_eq!(k.len(), 6, "{k:?}");
        assert!(k.iter().all(|c| c.matches("alpha = a0 << 8;").count() == 1 && c.matches("border = r0 << 8;").count() == 1));
    }

    #[test]
    fn left_alone() {
        // an operand written on the way, a global operand, an address taken, a call in the value, a block in the way
        assert!(kids("void f(s32 a0) {\n    s32 x;\n    x = a0 << 8;\n    g();\n    a0 = 1;\n    h(x);\n}\n").is_empty());
        assert!(kids("void f(void) {\n    s32 x;\n    x = gVal << 8;\n    g();\n    h();\n    k(x);\n}\n").is_empty());
        assert!(kids("void f(s32 a0) {\n    s32 x;\n    x = a0 << 8;\n    g(&x);\n    h();\n    k(x);\n}\n").is_empty());
        assert!(kids("void f(s32 a0) {\n    s32 x;\n    x = m(a0);\n    g();\n    h();\n    k(x);\n}\n").is_empty());
        assert!(kids("void f(s32 a0) {\n    s32 x;\n    x = a0 << 8;\n    if (a0) {\n        g();\n    }\n    h();\n    k(x);\n}\n").is_empty());
    }
}
