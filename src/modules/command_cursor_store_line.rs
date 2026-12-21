//! Rust-only repair: `command_cursor_post_step`'s cursor step written on the command's own line, with the command's
//! stores joined onto it.
//!
//! ```text
//! *(s32 *)((s8 *)arg0 + 0) = 0xDA380003;          cmd = (s8 *)arg0;
//! *(s32 **)((s8 *)arg0 + 4) = &D;             ->  arg0 = (s8 *)arg0 + 8; *(s32 *)((s8 *)cmd + 0) = 0xDA380003; *(s32 **)((s8 *)cmd + 4) = &D;
//! next(arg0 + 8);                                 next(arg0);
//! ```
//!
//! IDO's as1 schedules a block by source line numbers, so the line the step `P = P + 8` sits on decides where its
//! `addiu` goes: on a line of its own ahead of the stores it is emitted before them (`addiu $a0, $a0, 8; sw ..($v0)`),
//! on the stores' line it sinks into the call's delay slot as the target has it. A 15-instruction gSPMatrix wrapper in
//! an N64 puzzle game (IDO 5.3 -O2 -mips3 -32) was 270 with `command_cursor_post_step`'s child (step on its own line)
//! and 330 with the stores on two lines too; the copy and the step written on the stores' line (`g = arg0++; g->w0 =
//! ..; g->w1 = ..;` in the game's spelling) was byte-identical. The same conditions as `command_cursor_post_step`;
//! proposals, the byte judge decides.
use super::RustRepairMeta;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "command_cursor_store_line",
    families: &["command_cursor_store_line"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    super::command_cursor_post_step::children(source, name, true)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "command_cursor_store_line.variants" || a.len() < 2 {
        return None;
    }
    let v = variants(&text(a[0]), &text(a[1]));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::super::cs;
    use super::*;

    const WRAPPER: &str = "void func_800AD2FC(void *);\nextern s32 D_800D9110;\n\nvoid func_800AD970(u8 *arg0) {\n    *(s32 *)((s8 *)arg0 + 0) = 0xDA380003;\n    *(s32 **)((s8 *)arg0 + 4) = &D_800D9110;\n    func_800AD2FC(arg0 + 8);\n}\n";

    fn children(src: &str, name: &str) -> Vec<String> {
        variants(&cs(src), &cs(name)).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn step_and_stores_share_the_command_line() {
        let found = children(WRAPPER, "func_800AD970");
        assert_eq!(found.len(), 1, "{found:?}");
        let c = &found[0];
        // The exact child that judged 0 (IDO 5.3 -O2 -mips3 -32).
        assert!(c.contains("{\n    s8 *cmd;\n    cmd = (s8 *)arg0;\n    arg0 = (s8 *)arg0 + 8; *(s32 *)((s8 *)cmd + 0) = 0xDA380003; *(s32 **)((s8 *)cmd + 4) = &D_800D9110;\n    func_800AD2FC(arg0);\n}"), "{c}");
        let family: String = variants(&cs(WRAPPER), &cs("func_800AD970"))[0].0.iter().collect();
        assert_eq!(family, "command_cursor_store_line");
    }

    #[test]
    fn a_run_already_on_one_line_keeps_it() {
        let src = WRAPPER.replace(";\n    *(s32 **)", "; *(s32 **)");
        let found = children(&src, "func_800AD970");
        assert!(found[0].contains("arg0 = (s8 *)arg0 + 8; *(s32 *)((s8 *)cmd + 0) = 0xDA380003; *(s32 **)((s8 *)cmd + 4) = &D_800D9110;\n"), "{}", found[0]);
    }

    #[test]
    fn a_comment_between_stores_is_left_where_it_is() {
        let src = WRAPPER.replace(";\n    *(s32 **)", "; /* w1 */\n    *(s32 **)");
        let found = children(&src, "func_800AD970");
        assert_eq!(found.len(), 1);
        assert!(found[0].contains("arg0 = (s8 *)arg0 + 8; *(s32 *)((s8 *)cmd + 0) = 0xDA380003; /* w1 */\n    *(s32 **)"), "{}", found[0]);
    }

    #[test]
    fn nothing_where_the_post_step_family_declines() {
        let src = "void f(void *p) {\n    *(s32 *)((s8 *)p + 0) = 1;\n    *(s32 *)((s8 *)p + 4) = 2;\n}\n";
        assert!(children(src, "f").is_empty());
    }

    #[test]
    fn dispatch_decodes_its_arguments() {
        use super::super::fmt::{list, s, tuple};
        let (src, name) = (s(&cs(WRAPPER))[2..].to_string(), s(&cs("func_800AD970"))[2..].to_string());
        let got = dispatch("command_cursor_store_line.variants", &[&src, &name]).unwrap();
        let expect = variants(&cs(WRAPPER), &cs("func_800AD970"));
        assert_eq!(expect.len(), 1);
        assert_eq!(got, list(&expect, |(f, t)| tuple(&[s(f), s(t)])));
        assert!(dispatch("other.variants", &[WRAPPER, "func_800AD970"]).is_none());
    }
}
