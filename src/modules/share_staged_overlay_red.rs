//! Reuse a red-channel local across independent overlay scopes.
use super::c_scan::enclosing_block;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "share_staged_overlay_red";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 114,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn string(value: &[char]) -> String {
    value.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "u16 vertexColorRed;") {
        return vec![];
    }
    let Some(function) = view(source, name) else {
        return vec![];
    };
    let clean = &function.clean;
    let start = function.opening;
    let stop = function.end;
    let token = re(r"\bvertexColorRed\b");
    if token.search(&clean[..start], 0).is_some()
        || re(r"\boverlayThirdRed\b").search(clean, 0).is_some()
    {
        return vec![];
    }
    let local = re_m(r"^([ \t]*)u16 vertexColorRed;\r?\n");
    let declarations = finditer(&local, clean, start + 1, stop);
    if declarations.len() < 2
        || finditer(&token, clean, start + 1, stop).len() != 3 * declarations.len()
    {
        return vec![];
    }

    let write = re_m(&format!(
        r"^[ \t]*(vertexColorRed) = \(\(u32\) \({IDENT} & 0xF800\) >> 8\);\r?$"
    ));
    let read = re_m(&format!(
        r"^[ \t]*({IDENT})->rg = \(s16\) \(({IDENT}) \+ \(\(s32\) \((vertexColorRed) << 0x10\) >> 8\)\);\r?$"
    ));
    let labels = re_m(&format!(r"^[ \t]*({IDENT}):"));
    let mut edits: Vec<Edit> = Vec::new();
    let mut prior_end = start;
    let mut primary_red = None;

    for declaration in declarations {
        let (lo, hi) = span(&declaration, 0);
        let Some(opening) = enclosing_block(clean, lo as isize, start as isize)
            .and_then(|at| usize::try_from(at).ok())
        else {
            return vec![];
        };
        if opening < prior_end || clean[opening + 1..lo].iter().any(|c| !c.is_whitespace()) {
            return vec![];
        }
        let Some(end) = close(clean, opening, '{', '}') else {
            return vec![];
        };
        let writes = finditer(&write, clean, hi, end);
        let reads = finditer(&read, clean, hi, end);
        let ([set], [store]) = (writes.as_slice(), reads.as_slice()) else {
            return vec![];
        };
        let (set_lo, set_hi) = span(set, 1);
        let (store_lo, store_hi) = span(store, 3);
        let mentions = finditer(&token, clean, opening + 1, end);
        if set_lo >= store_lo || mentions.len() != 3 {
            return vec![];
        }

        // No jump from another arm can enter the scope after its assignment.
        for label in finditer(&labels, clean, opening + 1, end) {
            let name = string(group(clean, &label, 1));
            let jump = re(&format!(r"\bgoto\s+{name}\s*;"));
            if jump.search(&clean[start..opening], 0).is_some()
                || jump.search(&clean[end..stop], 0).is_some()
            {
                return vec![];
            }
        }
        let Some(parent) = enclosing_block(clean, opening as isize, start as isize)
            .and_then(|at| usize::try_from(at).ok())
        else {
            return vec![];
        };
        let output = string(group(clean, store, 1));
        let green = string(group(clean, store, 2));
        let primary = re_m(&format!(
            concat!(
                r"^[ \t]*s32 ({id}) = \(\(s32\) \(({id}) << 0x10\) >> 8\);\r?\n",
                r"[ \t]*{output}->rg = \(s16\) \({green} \+ \1\);\r?$"
            ),
            id = IDENT,
            output = output,
            green = green,
        ));
        let candidates = finditer(&primary, clean, parent + 1, opening);
        let Some(before_overlay) = candidates.last() else {
            return vec![];
        };
        let red = string(group(clean, before_overlay, 2));
        if primary_red.as_ref().is_some_and(|earlier| earlier != &red) {
            return vec![];
        }
        primary_red = Some(red);
        prior_end = end;

        edits.push((lo, hi, vec![]));
        edits.push((set_lo, set_hi, cs("overlayThirdRed")));
        edits.push((store_lo, store_hi, cs("overlayThirdRed")));
    }

    if let Some(red) = primary_red {
        let related = re_m(&format!(r"^([ \t]*)u32 {red};(\r?\n)"));
        let matches = finditer(&related, clean, start + 1, stop);
        let [declaration] = matches.as_slice() else {
            return vec![];
        };
        let (position, end) = span(declaration, 0);
        if enclosing_block(clean, position as isize, start as isize) != Some(start as isize) {
            return vec![];
        }
        let indent = string(group(clean, declaration, 1));
        let newline = string(group(clean, declaration, 2));
        edits.push((
            end,
            end,
            cs(&format!("{indent}u16 overlayThirdRed;{newline}")),
        ));
        return vec![(cs(FAMILY), edit(source, &edits))];
    }
    vec![]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "share_staged_overlay_red.variants" {
        return None;
    }
    let [source, name] = args else {
        return None;
    };
    Some(list(
        &variants(&text(source), &text(name)),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ARM: &str = concat!(
        "{\ns32 shifted = ((s32) (primaryRed << 0x10) >> 8);\n",
        "out->rg = (s16) (green + shifted);\n}\n",
        "if (overlay) {\nu16 vertexColorRed;\n",
        "vertexColorRed = ((u32) (raw & 0xF800) >> 8);\n",
        "out->rg = (s16) (green + ((s32) (vertexColorRed << 0x10) >> 8));\n}\n"
    );

    fn candidates(arm1: &str, arm2: &str) -> Vec<(Text, Text)> {
        let source = format!(
            "void f(void) {{\nu32 primaryRed;\nswitch (mode) {{\ncase 1:\n{{\n{arm1}}}\nbreak;\ncase 2:\n{{\n{arm2}}}\nbreak;\n}}\n}}"
        );
        variants(&cs(&source), &cs("f"))
    }

    #[test]
    fn shares_red_after_the_primary_color_declaration() {
        let result = candidates(ARM, ARM);
        assert_eq!(result.len(), 1);
        let code = string(&result[0].1);
        assert!(code.contains("u32 primaryRed;\nu16 overlayThirdRed;\n"));
        assert!(!code.contains("vertexColorRed"));
        assert_eq!(code.matches("overlayThirdRed = ").count(), 2);
        assert_eq!(code.matches("overlayThirdRed <<").count(), 2);
    }

    #[test]
    fn keeps_escaping_locals_and_cross_arm_entries_separate() {
        let exposed = ARM.replace(
            "out->rg = (s16) (green + ((s32)",
            "use(&vertexColorRed);\nout->rg = (s16) (green + ((s32)",
        );
        assert!(candidates(ARM, &exposed).is_empty());
        let jumping = format!("goto second_overlay;\n{ARM}");
        let labelled = ARM.replace("vertexColorRed = ", "second_overlay:\nvertexColorRed = ");
        assert!(candidates(&jumping, &labelled).is_empty());
        assert!(candidates(ARM, "").is_empty());
    }
}
