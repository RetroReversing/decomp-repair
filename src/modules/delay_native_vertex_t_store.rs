//! Try writing the native vertex's T halfword just before publishing the next vertex.
use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::narrow_store_repairs::declared;
use super::pattern_repairs::{contains, finditer, group, re_m, rstrip, span};
use super::vertex_texture_scalar_stores::texture_cursors;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "delay_native_vertex_t_store";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 124,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "->t = (s16)") || !contains(source, "->ba = (s16)") {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let head = &part.clean[..part.opening];
    let context = [head, &['\n'], &super::csource::blank(header)].concat();
    let arch = cs("mips");
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*include\b").search(&context, 0).is_some()
        || [("s16", (16, true)), ("s32", (32, true))]
            .into_iter()
            .any(|(name, layout)| scalar(&cs(name), &context, Some(&arch), &[]) != Some(layout))
    {
        return vec![];
    }
    let macros = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b"));
    let macros = macros.find_all(&context);
    let clean = &part.clean;
    let mut out = Vec::new();
    for cursor in texture_cursors(source, clean, header, part.opening, part.end) {
        // The intervening expressions may read only local values. The
        // two color blocks use independent locals to form their halfwords.
        let run = re_m(&format!(concat!(
            r"^[ \t]*{p}->s = \(s16\) {id};\r?\n",
            r"([ \t]*{p}->t = \(s16\) ({id});\r?\n)",
            r"[ \t]*\{{\r?\n[ \t]*s32 ({id}) = \(\(s32\) \((?:\(u32\)[ \t]*)?({id}) << 0x10\) >> 8\);\r?\n",
            r"[ \t]*{p}->rg = \(s16\) \(\3 \+ ({id})\);\r?\n[ \t]*\}}\r?\n",
            r"[ \t]*\{{\r?\n[ \t]*s32 ({id}) = \(\(s32\) \((?:\(u32\)[ \t]*)?({id}) << 0x10\) >> 8\);\r?\n",
            r"[ \t]*{p}->ba = \(s16\) \(\6 \+ (?:({id})|\(({id}) & 0xFF\))\);\r?\n[ \t]*\}}\r?\n",
            r"[ \t]*{p}->z = \(s16\) \(?({id})\)?;\r?\n",
            r"([ \t]*{p}\+\+;)"
        ), p = cursor, id = IDENT));
        for matched in finditer(&run, clean, part.opening, part.end) {
            let (start, end) = span(&matched, 0);
            if !matches!(rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
                || source[start..end] != clean[start..end]
                || macros.iter().any(|m| {
                    let spelling: String = group(&context, m, 1).iter().collect();
                    re_m(&format!(r"\b{spelling}\b")).search(&clean[start..end], 0).is_some()
                })
            {
                continue;
            }
            let (lo, hi) = span(&matched, 1);
            let reads_local_scalar = |index: usize| {
                let variable = group(clean, &matched, index);
                declared(&part, variable, lo, header).is_some_and(|(kind, stars)| {
                    stars.is_empty()
                        && scalar(&kind, &context, Some(&arch), &[]).is_some()
                        && !address_taken(part.body(), variable)
                })
            };
            let alpha = if matched[16].is_some() { 8 } else { 9 };
            if ![2, 4, 5, 7, alpha, 10].into_iter().all(reads_local_scalar) {
                continue;
            }
            let insert = span(&matched, 11).0;
            out.push((cs(FAMILY), edit(source, &[
                (lo, hi, vec![]),
                (insert, insert, source[lo..hi].to_vec()),
            ])));
            if out.len() == 12 {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "delay_native_vertex_t_store.variants" {
        return None;
    }
    let [source, name, header] = args else { return None };
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, child)| tuple(&[s(family), s(child)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "
typedef signed short s16;
typedef signed int s32;
typedef unsigned short u16;
typedef unsigned int u32;
typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Vertex;
extern Vertex *cursor;
";

    const BODY: &str = "
void draw(void) {
s16 value_t;
s32 depth;
s16 tex_s;
u16 red;
u16 green;
u16 blue;
u16 alpha;
value_t = 80;
cursor->s = (s16) tex_s;
cursor->t = (s16) value_t;
{
s32 packed = ((s32) ((u32)red << 0x10) >> 8);
cursor->rg = (s16) (packed + green);
}
{
s32 packed = ((s32) (blue << 0x10) >> 8);
cursor->ba = (s16) (packed + (alpha & 0xFF));
}
cursor->z = (s16) (depth);
cursor++;
}
";

    #[test]
    fn delays_only_t_until_after_the_depth_store() {
        let expected = BODY
            .replace("cursor->t = (s16) value_t;\n", "")
            .replace("cursor++;", "cursor->t = (s16) value_t;\ncursor++;");
        let result = variants(&cs(BODY), &cs("draw"), &cs(HEADER));
        assert_eq!(result, vec![(cs(FAMILY), cs(&expected))]);
    }

    #[test]
    fn leaves_an_escaped_texture_local_or_interrupting_call_alone() {
        for body in [
            BODY.replace("value_t = 80;", "value_t = 80;\nescape(&value_t);"),
            BODY.replace("cursor->z =", "work();\ncursor->z ="),
            BODY.replace("u16 red;\n", ""),
        ] {
            assert!(variants(&cs(&body), &cs("draw"), &cs(HEADER)).is_empty());
        }
        let header = format!("{HEADER}\n#define green read_green()");
        assert!(variants(&cs(BODY), &cs("draw"), &cs(&header)).is_empty());
    }
}
