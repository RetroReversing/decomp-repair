//! Rust-only repair: `struct_retype_raw_offsets` for a source that spells its raw field accesses with its own macro.
//!
//! Saved bests often carry a local copy of m2c's field macro under another name
//! (`#define F(e, t, o) (*(t)((s8 *)(e) + (o)))`), and `struct_retype_raw_offsets` only reads `M2C_FIELD(...)`, so it
//! never offered the struct view for them. The struct view is a real source difference under GCC 2.x: a member
//! access is a `MEM_IN_STRUCT_P` memory reference, and 2.7.2's alias test treats one as independent of a scalar at a
//! fixed address, so the first scheduler can hoist a global's load (`lui; lw gCurrentTask`) above the stores through
//! the pointer. Through the macro's pointer arithmetic the load stays below every store. A KMC 2.7.2 actor spawner
//! (231 instructions) went 450 -> 0 with exactly this child (hypothesis from the dumps: the load lost its
//! dependences on the 14 stores before it once they were member stores).
//!
//! The macro's uses in the function are read as `M2C_FIELD`, the struct retype runs on that, and the uses it left raw
//! go back to the macro's own name.
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "field_macro_struct_retype",
    families: &["field_macro_struct_retype"],
    needs: &["source", "name"],
    order: 1001,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "field_macro_struct_retype";

fn t(x: &[char]) -> String { x.iter().collect() }

/// The names of the function-like macros the source defines with m2c's field shape:
/// `#define NAME(e, t, o) (*(t)((s8 *)(e) + (o)))` (any byte type for the cast, optional outer parentheses). The flag
/// is true for the `(*(t *)...)` spelling, whose `t` is the pointee's type.
fn field_macros(source: &[char]) -> Vec<(Text, bool)> {
    let shape = re(&format!(
        r"(?m)^[ \t]*#[ \t]*define[ \t]+({IDENT})\(\s*({IDENT})\s*,\s*({IDENT})\s*,\s*({IDENT})\s*\)[ \t]+\(?\s*\*\s*\(\s*({IDENT})\s*(\*?)\s*\)\s*\(\s*\(\s*(?:s8|u8|char|unsigned char|signed char)\s*\*\s*\)\s*\(\s*({IDENT})\s*\)\s*\+\s*\(\s*({IDENT})\s*\)\s*\)\s*\)?[ \t]*$"
    ));
    let mut out = vec![];
    for m in shape.find_all(source) {
        let (e, ty, o) = (group(source, &m, 2), group(source, &m, 3), group(source, &m, 4));
        if group(source, &m, 5) == ty && group(source, &m, 7) == e && group(source, &m, 8) == o && e != ty && e != o && ty != o {
            out.push((group(source, &m, 1).to_vec(), !group(source, &m, 6).is_empty()));
        }
    }
    out
}

type Text = Vec<char>;

fn rename(text: &[char], from: &str, to: &str) -> Text {
    let pat = re(&format!(r"\b{}\s*\(", regex_escape(from)));
    let mut out: Text = vec![];
    let mut at = 0;
    for m in pat.find_all(text) {
        let (s, e) = (m[0].unwrap(), m[1].unwrap());
        out.extend_from_slice(&text[at..s]);
        out.extend(to.chars());
        out.push('(');
        at = e;
    }
    out.extend_from_slice(&text[at..]);
    out
}

/// Each `M2C_FIELD(e, T, o)` use with its type argument one pointer deeper (`star`) or shallower.
fn restar(text: &[char], star: bool) -> Text {
    let uses = re(r"\bM2C_FIELD\(\s*[^,()]*(?:\([^()]*\))?[^,()]*,\s*([^,()]+?)(\s*\*)?\s*(?=,)");
    let mut out: Text = vec![];
    let mut at = 0;
    for m in uses.find_all(text) {
        let (type_end, end) = (m[3].unwrap(), m[1].unwrap());
        out.extend_from_slice(&text[at..type_end]);
        if star {
            out.extend_from_slice(&text[type_end..end]);
            out.extend(" *".chars());
        }
        at = end;
    }
    out.extend_from_slice(&text[at..]);
    out
}

fn regex_escape(s: &str) -> String { t(&super::escape(&cs(s))) }

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    if re(r"\bM2C_FIELD\b").search(source, 0).is_some() { return vec![] }
    let mut out: Vec<(String, Text)> = vec![];
    for (mac, pointee) in field_macros(source) {
        let mac_s = t(&mac);
        // Rename only the uses (a call-shaped name), never the #define itself: `#define F(` is preceded by `define`.
        let define = re(&format!(r"(?m)^[ \t]*#[ \t]*define[ \t]+{}\(", regex_escape(&mac_s)));
        let Some(d) = define.search(source, 0) else { continue };
        let (ds, de) = (d[0].unwrap(), d[1].unwrap());
        let mut renamed: Text = rename(&source[..ds], &mac_s, "M2C_FIELD");
        renamed.extend_from_slice(&source[ds..de]);
        let body = rename(&source[de..], &mac_s, "M2C_FIELD");
        renamed.extend(if pointee { restar(&body, true) } else { body });
        let Some(children) = super::struct_retype_raw_offsets::variants(&renamed, name) else { continue };
        for (_, child) in children {
            let back = rename(&if pointee { restar(&child, false) } else { child }, "M2C_FIELD", &mac_s);
            if back != source && !out.iter().any(|(_, c)| *c == back) {
                out.push((FAMILY.to_string(), back));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "field_macro_struct_retype.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, x)| tuple(&[s(&cs(f)), s(x)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "#define F(e, t, o) (*(t)((s8 *)(e) + (o)))\nextern void *gCurrentTask;\nvoid *alloc(void);\nvoid run(void *);\nvoid spawn(void) {\n    s8 *a;\n\n    a = alloc();\n    F(a, s32 *, 0x194) = 4;\n    F(a, s16 *, 0x34) = 0;\n    F(a, f32 *, 0x68) = 256.0f;\n    *F(gCurrentTask, s32 **, 0x24) = (s32)a;\n    run(a);\n}\n";

    #[test]
    fn retypes_the_sources_own_field_macro_as_struct_members() {
        let res = variants(&cs(SRC), &cs("spawn"));
        assert!(!res.is_empty(), "no child");
        let child = t(&res[0].1);
        assert!(child.contains("typedef struct {"), "{child}");
        assert!(child.contains("((PtrRec_a *) a)->f194 = 4;"), "{child}");
        assert!(child.contains("((PtrRec_a *) a)->f34 = 0;"), "{child}");
        assert!(child.contains("((PtrRec_a *) a)->f68 = 256.0f;"), "{child}");
        // The macro stays defined and the global's single access keeps its own spelling.
        assert!(child.contains("#define F(e, t, o) (*(t)((s8 *)(e) + (o)))"), "{child}");
        assert!(child.contains("*F(gCurrentTask, s32 **, 0x24) = (s32)a;"), "{child}");
        assert!(!child.contains("M2C_FIELD"), "{child}");
    }

    #[test]
    fn reads_a_macro_that_takes_the_pointee_type() {
        let src = SRC.replace("(*(t)((s8 *)(e) + (o)))", "(*(t *)((s8 *)(e) + (o)))").replace(" *, 0x", ", 0x").replace("s32 **", "s32 *");
        let res = variants(&cs(&src), &cs("spawn"));
        assert!(!res.is_empty(), "no child");
        let child = t(&res[0].1);
        assert!(child.contains("((PtrRec_a *) a)->f194 = 4;"), "{child}");
        assert!(child.contains("*F(gCurrentTask, s32 *, 0x24) = (s32)a;"), "{child}");
    }

    #[test]
    fn leaves_sources_without_a_field_macro_alone() {
        let src = SRC.replace("#define F(e, t, o) (*(t)((s8 *)(e) + (o)))", "#define F(e, t, o) ((t)(e) + (o))");
        assert!(variants(&cs(&src), &cs("spawn")).is_empty());
        let m2c = SRC.replace("#define F", "#define M2C_FIELD_X").replace("F(a", "M2C_FIELD(a");
        assert!(variants(&cs(&m2c), &cs("spawn")).is_empty());
    }
}
