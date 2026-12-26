//! Rust-only repair: an m2c draft written again as typed C, in one child. Made for the GBA; what it needs of a draft is the
//! same for MIPS, where it is offered too (GCC 2.7.2 and SN 2.8.1 drafts: about half score better after it, some by half).
//!
//! m2c writes a Thumb function as sums of addresses, gotos and one local for each value. Each step back to what the compiler
//! was given scores worse until the others are there too, so the steps are made together: records and arrays of records
//! (`typed_record_loops`), tables at fixed addresses, `switch` from compare trees (`draft_switch`), loops and shared arms
//! (`draft_loops`), a `for` that GCC turned round (`draft_rotated`), bit-fields (`draft_bits`), frame cells as one array
//! (`draft_frame`), clamps (`draft_clamps`), and the order the target shows (`draft_target`). The list of options below is short and fixed: at most `MOST` children.
//!
//! A rule's sites are independent texts. This needs types, which value reaches which read, and what every jump leaves.
//! Every step is run against the source on made-up memories and left out where the two differ (`Checked`).
use super::c_tree::*;
use super::draft_bits::*;
use super::draft_clamps::*;
use super::draft_frame::*;
use super::draft_loops::*;
use super::draft_rotated::*;
use super::draft_switch::*;
use super::draft_target::*;
use super::draft_tree::*;
use super::loop_inductions::*;
use super::loop_tree::*;
use super::typed_record_loops::{forms, Checked, Options};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 190,
    lanes: &["draft", "beam", "local"],
    archs: &["thumb", "arm", "mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "typed_draft";
type Text = Vec<char>;

struct Out<'a> {
    header: &'a [char],
    name: &'a str,
    asm: &'a str,
    out: Vec<Text>,
}

impl Out<'_> {
    fn add(&mut self, t: Text) {
        if !self.out.contains(&t) && self.out.len() < MOST {
            self.out.push(t);
        }
    }

    /// `rewrite` applied to the function of `t`, when it changes it and `t` does the same.
    fn step(&self, t: &Text, on: &Checked, rewrite: &dyn Fn(&mut Draft)) -> Option<Text> {
        let mut d = load_plain(t, self.header, self.name)?;
        let was = d.body.clone();
        rewrite(&mut d);
        if d.body == was && render(t, &d) == *t {
            return None;
        }
        let new = render(t, &d);
        (new != *t && on.agrees(&new, self.header, self.asm)).then_some(new)
    }

    /// Reads the locals `names` from memory at each use, all or those for which that changes nothing.
    fn again(&self, t: &Text, on: &Checked, names: &[String]) -> Text {
        if names.is_empty() {
            return t.clone();
        }
        if let Some(e) = self.step(t, on, &|d| names.iter().for_each(|n| read_each_time(&mut d.body, n, &d.cx))) {
            return e;
        }
        let mut now = t.clone();
        for n in names.iter().take(24) {
            if let Some(x) = self.step(&now, on, &|d| read_each_time(&mut d.body, n, &d.cx)) {
                now = x;
            }
        }
        now
    }

    /// One form, tidied, with the values in `path.0` read again and then `path.1` done to it.
    fn finish(&mut self, t: Text, paths: &[(Again, Then)]) {
        let Some(on) = Checked::new(&t, self.header, self.name, self.asm) else { return self.add(t) };
        let tidy = self.step(&t, &on, &|d| {
            guarded_do(&mut d.body);
            plain_compares(&mut d.body, &d.cx);
            record_copies(&mut d.body, &d.cx);
        });
        let t = tidy.unwrap_or(t);
        let Some(d) = load_plain(&t, self.header, self.name) else { return self.add(t) };
        let names = loaded_once(&d);
        let symbols: Vec<String> = names.iter().filter(|n| from_symbol(&d, n)).cloned().collect();
        for (again, then) in paths {
            let t = match again {
                Again::Kept => t.clone(),
                Again::All => self.again(&t, &on, &names),
                Again::Symbols => self.again(&t, &on, &symbols),
            };
            let t = self.step(&t, &on, &|d| _ = early_address(d, self.asm) | element_first(d)).unwrap_or(t);
            let t = match then {
                Then::Nothing => t,
                Then::Staged => {
                    let t = self.step(&t, &on, &|d| _ = base_loaded_first(d, self.asm)).unwrap_or(t);
                    self.step(&t, &on, &|d| _ = mask_before_stores(d, self.asm)).unwrap_or(t)
                }
                Then::Heads => {
                    let t = self.step(&t, &on, &|d| _ = member_run(d)).unwrap_or(t);
                    let new = self.step(&t, &on, &|d| {
                        assigned_heads(&mut d.body);
                        early_ways_out(&mut d.body);
                        else_way_out(&mut d.body);
                        d.body = structure(std::mem::take(&mut d.body));
                    });
                    let t = new.unwrap_or(t);
                    self.step(&t, &on, &|d| _ = byte_locals(d)).unwrap_or(t)
                }
                Then::Clamps => {
                    let new = self.step(&t, &on, &|d| {
                        copy_is_the_parameter(d);
                        tests_without_sets(d);
                        smaller_of_two(d);
                        small_values_are_bytes(d);
                        plain_compares(&mut d.body, &d.cx);
                    });
                    // what the inline does is what stood there: the check can't run it
                    let t = new.unwrap_or(t);
                    let Some(mut d) = load_plain(&t, self.header, self.name) else { continue };
                    if clamps_as_inline(&mut d) {
                        let alone = render(&t, &d);
                        if guard_in_scopes(&mut d) {
                            self.add(render(&t, &d));
                        }
                        self.add(alone);
                    }
                    continue;
                }
                Then::Registers => {
                    let mut t = t;
                    let pairs = load_plain(&t, self.header, self.name).map_or(vec![], |d| of_one_register(&d));
                    for (a, b) in pairs.iter().take(12) {
                        t = self.step(&t, &on, &|d| map_body(&mut d.body, &mut |e| subst(e, b, &id(a)))).unwrap_or(t);
                    }
                    let passes: [&dyn Fn(&mut Draft); 5] = [&|d| _ = counts_without_copies(d), &|d| _ = copy_is_the_parameter(d), &|d| _ = steps_between_stores(d), &|d| _ = stack_address_last(d, self.asm), &|d| {
                        d.body = plain_loops(std::mem::take(&mut d.body));
                        d.body = write_loops(std::mem::take(&mut d.body), &d.cx, None);
                    }];
                    for pass in passes {
                        t = self.step(&t, &on, pass).unwrap_or(t);
                    }
                    // a parameter of another type is given another value by the check: nothing else changes here
                    let walked = load_plain(&t, self.header, self.name).and_then(|mut d| parameter_walks(&mut d).then(|| render(&t, &d)));
                    walked.unwrap_or(t)
                }
                Then::Bits | Then::Signs => self.step(&t, &on, &|d| _ = member_run(d)).unwrap_or(t),
            };
            let t = self.step(&t, &on, &|d| _ = guards_of_loops(&mut d.body, &d.cx)).unwrap_or(t);
            let bits = matches!(then, Then::Bits | Then::Signs).then(|| bit_fields(&t, self.header, self.name, "u8", *then == Then::Signs, big_endian(self.asm))).flatten();
            if bits.is_none() && *then == Then::Signs {
                continue;
            }
            self.add(bits.unwrap_or(t));
        }
    }
}

/// MIPS code (its registers have a `$`) whose `jr $ra` does not read as a little-endian word.
fn big_endian(asm: &str) -> bool {
    asm.contains('$') && !asm.contains("0800E003")
}

/// Which values a local holds are read from memory at each use.
enum Again {
    Kept,
    All,
    Symbols,
}

#[derive(PartialEq)]
enum Then {
    Nothing,
    /// Loads in loop heads (`while ((x = *p) != 255)`), early ways out, byte locals.
    Heads,
    /// Runs of member updates as one, and tests of single bits as bit-fields.
    Bits,
    /// The same, with a bit tested by its sign as a signed field.
    Signs,
    /// Clamps of a step against the record's members as an inline function.
    Clamps,
    /// What the target loads first in a local of its own: a handle's base, a flag byte masked before other stores.
    Staged,
    /// One local for each register, and the loops as they are written.
    Registers,
}

/// At most this many children.
const MOST: usize = 16;

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    let asm: String = asm.iter().collect();
    let Some(mut d) = load(source, header, &name) else { return vec![] };
    // a call that the draft has with too few arguments
    let mut callees: Vec<String> = lost_resolve(&mut d, &asm).into_iter().collect();
    callees.extend(moved_arguments(&mut d, &asm));
    let opened = callees.iter().fold(source.to_vec(), |s, callee| open_declaration(&s, callee));
    if opened != source {
        let (body, locals, vars) = (std::mem::take(&mut d.body), std::mem::take(&mut d.locals), std::mem::take(&mut d.cx.vars));
        let Some(new) = load(&opened, header, &name) else { return vec![] };
        d = new;
        (d.body, d.locals, d.cx.vars) = (body, locals, vars);
    }
    let source: &[char] = &opened;
    halfword_buffer(&mut d);
    slot_of_a_parameter(&mut d);
    lost_handle(&mut d);
    lost_jumps(&mut d.body);
    register_webs(&mut d);
    lost_names(&mut d);
    plain_steps(&mut d);
    steps_in_elements(&mut d, &asm);
    one_constants(&mut d);
    address_words(&mut d);
    dma_registers(&mut d, &asm);
    draft_faults(source, &mut d);
    handle_width(&mut d, &asm);
    stored_at_once(&mut d);
    base_before_test(&mut d, &asm);
    name_addresses(&mut d, &asm);
    carry_sums(&mut d);
    let mut o = Out { header, name: &name, asm: &asm, out: vec![] };
    let plain = render(source, &d);
    let mut bases = vec![plain.clone()];
    let on = Checked::new(&plain, header, &name, &asm);
    let mut turned = None;
    if let Some(on) = on {
        let steps: [&dyn Fn(&mut Draft); 9] = [
            &known_values,
            &|d| {
                own_tails(&mut d.body, 8);
                d.body = plain_loops(std::mem::take(&mut d.body));
                join_tests(&mut d.body);
                d.body = structure(std::mem::take(&mut d.body));
            },
            &|d| {
                d.body = plain_loops(std::mem::take(&mut d.body));
                rolled_search(&mut d.body, &d.cx);
            },
            &|d| _ = tails_into_arms(&mut d.body, &d.cx),
            &|d| {
                stores_into_arms(d);
                known_values(d);
            },
            &|d| {
                compare_trees(&mut d.body, &d.cx);
                arms_in_order(&mut d.body, &asm);
            },
            &|d| _ = lost_zero(d, &asm),
            &|d| _ = second_copy(d, &asm),
            &|d| _ = word_constants(d),
        ];
        let on = &on;
        let run = |mut now: Text, steps: &[&dyn Fn(&mut Draft)]| {
            for s in steps {
                now = o.step(&now, on, s).unwrap_or(now);
            }
            now
        };
        bases.push(run(plain.clone(), &steps));
        // a `for` with a way out at its head, which the compiler turned round
        let mut t = run(plain.clone(), &[&|d| d.body = plain_loops(structure(std::mem::take(&mut d.body))), &|d| _ = copies_are_parameters(d), &|d| _ = call_width(d), &|d| split_locals(d), &|d| _ = stepped_global(d)]);
        if let Some(names) = load_plain(&t, header, &name).map(|d| loaded_once(&d).into_iter().filter(|n| from_symbol(&d, n)).collect::<Vec<_>>()) {
            t = o.again(&t, on, &names);
        }
        let any = std::cell::Cell::new(false);
        let new = o.step(&t, on, &|d| {
            d.body = plain_loops(std::mem::take(&mut d.body));
            any.set(turned_loops(&mut d.body, &d.cx));
        });
        if let (Some(mut t), true) = (new, any.get()) {
            let pairs = load_plain(&t, header, &name).map_or(vec![], |d| of_one_register(&d));
            for (a, b) in pairs.iter().take(12) {
                t = o.step(&t, on, &|d| map_body(&mut d.body, &mut |e| subst(e, b, &id(a)))).unwrap_or(t);
            }
            turned = Some(t);
        }
        // one copy of what several arms share, at the end of the loop
        if let Some(t) = o.step(&plain, on, &|d| {
            d.body = plain_loops(std::mem::take(&mut d.body));
            if shared_blocks_last(&mut d.body) {
                starts_first(d);
            }
        }) {
            bases.push(run(t, &[&known_values]));
        }
    }
    let with = |inlined, cursors| Options { shared: true, inlined, flat: true, whole: true, cursors, ..Options::default() };
    let all = [with(false, false), with(true, false), with(true, true), Options { param_copies: true, ..with(true, false) }, Options { held: true, ..with(true, false) }];
    // what the steps made says more than what they started from
    if bases.len() > 1 && bases[1] != bases[0] {
        bases.remove(0);
    } else {
        bases.dedup();
    }
    if let Some(t) = turned {
        if let Some(t) = forms(&t, &name, header, &asm, &[all[1]]).pop() {
            o.finish(t, &[(Again::Kept, Then::Nothing), (Again::Kept, Then::Staged)]);
        }
    }
    for base in bases {
        // offsets worked out from memory are said again where they are used, so that every access shows its index
        let base = (|| {
            let on = Checked::new(&base, header, &name, &asm)?;
            let split = o.step(&base, &on, &|d| split_locals(d)).unwrap_or(base.clone());
            let d = load_plain(&split, header, &name)?;
            let names: Vec<String> = loaded_once(&d).into_iter().filter(|n| worked_out(&d, n)).collect();
            let base = o.again(&split, &on, &names);
            Some(o.step(&base, &on, &|d| {
                steps_in_place(d);
                carry_sums(d);
            }).unwrap_or(base))
        })()
        .unwrap_or(base);
        use Again::*;
        use Then::*;
        let paths: [&[(Again, Then)]; 5] =
            [&[(Kept, Nothing), (Symbols, Nothing), (All, Clamps)], &[(Kept, Nothing), (All, Nothing), (Symbols, Nothing), (Kept, Bits), (Kept, Signs)], &[(All, Nothing)], &[(All, Nothing)], &[(Kept, Nothing)]];
        for (option, paths) in all.iter().zip(paths) {
            if let Some(t) = forms(&base, &name, header, &asm, &[*option]).pop() {
                o.finish(t, paths);
            }
        }
        o.finish(base, &[(Kept, Heads), (All, Heads), (All, Registers)]);
    }
    // the function as it was, only printed again, is no child
    let same = load_plain(source, header, &name).map(|d| render(source, &d));
    o.out.retain(|t| same.as_ref() != Some(t));
    o.out.into_iter().map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "typed_draft.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::loop_types::Cx;
    use super::*;

    const TYPES: &str = "typedef unsigned char u8; typedef signed char s8; typedef unsigned short u16; typedef short s16; typedef unsigned int u32; typedef int s32;\n";

    fn children(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(TYPES), &cs(asm)).into_iter().map(|x| x.1.into_iter().collect()).collect()
    }

    fn some(source: &str, asm: &str, wanted: &[&str]) {
        let all = children(source, asm);
        assert!(all.len() <= MOST);
        assert!(all.iter().any(|t| wanted.iter().all(|w| t.contains(w))), "{wanted:?} in none of\n{}", all.join("\n=====\n"));
    }

    fn after(source: &str, rewrite: impl Fn(&mut Vec<S>, &Cx)) -> String {
        let source = cs(source);
        let mut d = load(&source, &cs(TYPES), "f").unwrap();
        let mut body = std::mem::take(&mut d.body);
        rewrite(&mut body, &d.cx);
        d.body = body;
        render(&source, &d).into_iter().collect()
    }

    /// The parameter's word is a pointer to a record with rows of a third one: both are declared before the parameter's.
    #[test]
    fn a_record_moves_up_with_the_ones_it_is_made_of() {
        let source = "void f(u8 *arg0) {\n    s32 temp_r0;\n    temp_r0 = *(s32 *) ((s8 *) arg0 + 8);\n    *(u16 *) ((s8 *) arg0 + 2) = *(u16 *) ((s8 *) temp_r0 + *(u8 *) arg0 * 0xC + 0x14);\n    *(s32 *) ((s8 *) arg0 + 0x10) = *(s32 *) ((s8 *) temp_r0 + *(u8 *) arg0 * 0xC + 0x10);\n}\n";
        let all = children(source, "");
        assert!(all.iter().any(|t| t.contains("    Rec_temp_r0 *unk8;\n")), "{all:#?}");
        for t in &all {
            for r in ["Rec_temp_r0_10", "Rec_temp_r0", "Rec_arg0"] {
                let word = |x: &str| x.split(|c: char| !c.is_alphanumeric() && c != '_').any(|w| w == r);
                if let Some(made) = t.find(&format!("}} {r};")) {
                    assert!(!word(&t[..made]), "{r} is used before it is declared:\n{t}");
                }
            }
        }
    }

    #[test]
    fn a_turned_loop_is_a_for_with_its_way_out_at_the_head() {
        let source = "void use(s32);\nextern s32 G;\nvoid f(u8 *arg0, u8 arg1) {\nu8 var_r4;\nu8 var_r5;\nvar_r4 = 0;\nif (arg1 > 0U) {\nvar_r5 = *arg0;\nif (G != 9) {\nloop_1:\nuse(var_r5);\nvar_r4 += 1;\nif (var_r4 < arg1) {\nvar_r5 = arg0[var_r4];\nif (G != 9) {\ngoto loop_1;\n}\n}\n}\n}\n}\n";
        some(source, "", &["for (var_r4 = 0; var_r4 < arg1; var_r4++)", "var_r5 = arg0[var_r4];", "if (G == 9)"]);
    }

    #[test]
    fn a_table_filled_row_by_row_is_an_array_of_records() {
        let mut body = String::new();
        for r in 0..4 {
            for c in 0..3 {
                body += &format!("*(s8 *) ((s8 *) 0x03001000 + {}) = {};\n", r * 4 + c, r * 7 + c);
            }
        }
        some(&format!("void f(void) {{\n{body}}}\n"), "ldr r0, _1 @ =0x03001000", &["unk0[4];", "D_03001000.unk0[3].unk2 = 23;"]);
    }

    #[test]
    fn a_second_constant_inside_a_table_is_no_table() {
        let source = "void f(void) {\n*(u8 *) (0x03001000 + 1) = 2;\n*(u8 *) (0x03001000 + 0x30) = 3;\n*(u8 *) (0x03001020 + 4) = 5;\n}\n";
        some(source, "ldr r0, _1 @ =0x03001000\nldr r0, _2 @ =0x03001020", &["D_03001000.unk24 = 5;"]);
        assert!(children(source, "ldr r0, _1 @ =0x03001000\nldr r0, _2 @ =0x03001020").iter().all(|t| !t.contains("D_03001020")));
    }

    #[test]
    fn a_compare_tree_is_a_switch() {
        let source = "void g(s32);\nvoid f(s32 a) {\nif (a == 1) { g(5); } else { if (a > 1) { if (a == 2) { g(6); } else { g(9); } } else { if (a == 0) { g(4); } else { g(9); } } }\n}\n";
        some(source, "", &["switch (a)", "case 0:", "case 2:", "default:"]);
    }

    #[test]
    fn the_arms_stand_as_the_target_has_them() {
        let asm = "cmp r0, #1\nbeq _B\ncmp r0, #2\nbeq _A\ncmp r0, #3\nbeq _C\n_A:\nmovs r0, #1\n_B:\nmovs r0, #2\n_C:\nmovs r0, #3\n";
        let t = after("void g(s32);\nvoid f(s32 a) {\nswitch (a) { case 1: g(1); break; case 2: g(2); break; case 3: g(3); break; }\n}\n", |b, _| assert!(arms_in_order(b, asm)));
        let at = |w: &str| t.find(w).unwrap();
        assert!(at("case 2:") < at("case 1:") && at("case 1:") < at("case 3:"), "{t}");
    }

    #[test]
    fn a_blocks_shared_by_arms_stand_once_at_the_end_of_the_loop() {
        let source = "s32 key(void);\nvoid draw(s32);\nvoid idle(void);\nvoid f(s32 n) {\ns32 k;\ns32 x;\nx = 0;\ntop:\nk = key();\nif (k & 1) {\nif (x == n) {\nx = 0;\ngoto tail;\n}\nx = x + 2;\ntail:\ndraw(x);\ngoto top;\n}\nif (k & 2) {\nx = x - 1;\ngoto tail;\n}\nif (!(k & 4)) {\ngoto top;\n}\nidle();\n}\n";
        let t = after(source, |b, _| assert!(shared_blocks_last(b)));
        assert_eq!(t.matches("draw(x);").count(), 1, "{t}");
        assert!(t.contains("while (1)") && t.contains("break;") && !t.contains("goto top"), "{t}");
        assert!(t.find("draw(x);") > t.find("x - 1"), "{t}");
    }

    #[test]
    fn a_loop_with_another_inside_is_left() {
        let source = "s32 key(void);\nvoid f(void) {\ns32 k;\ntop:\nk = key();\nwhile (k > 3) { k--; }\nif (k) { goto top; }\n}\n";
        after(source, |b, _| assert!(!shared_blocks_last(b)));
    }

    #[test]
    fn a_store_two_arms_share_is_in_both() {
        let source = "void f(u8 *p, s32 a) {\nif (a > 3) {\np[0] = 1;\ngoto on;\n}\nif (a > 1) {\np[1] = 2;\non:\np[2] = 7;\n}\n}\n";
        let t = after(source, |b, _| assert!(own_tails(b, 8)));
        assert_eq!(t.matches("p[2] = 7;").count(), 2, "{t}");
    }

    #[test]
    fn a_bit_only_tested_and_set_is_a_field() {
        let source = "typedef struct { u8 unk0; u8 unk1; } Thing;\nvoid f(Thing *p) {\nif ((s32) (p->unk0 << 0x1D) < 0) { p->unk1 = 3; }\np->unk0 = p->unk0 | 0x10;\n}\n";
        let t: String = bit_fields(&cs(source), &cs(TYPES), "f", "u8", false, false).unwrap().into_iter().collect();
        assert!(t.contains("u8 unk0_2 : 1;") && t.contains("if (p->unk0_2)") && t.contains("p->unk0_4 = 1;"), "{t}");
        // on MIPS the first field is the top one
        let big: String = bit_fields(&cs(source), &cs(TYPES), "f", "u8", false, true).unwrap().into_iter().collect();
        assert!(big.find("unk0_4 : 1;").unwrap() < big.find("unk0_2 : 1;").unwrap() && big.contains("u8 unk0_pad5 : 3;\n    u8 unk0_4 : 1;"), "{big}");
        assert!(big_endian("jr $ra") && !big_endian("0800E003 jr $ra") && !big_endian("bx lr"));
        // read whole somewhere: the byte stays
        let whole = source.replace("p->unk1 = 3;", "p->unk1 = p->unk0;");
        assert!(bit_fields(&cs(&whole), &cs(TYPES), "f", "u8", false, false).is_none());
    }

    #[test]
    fn a_word_that_holds_bytes_only_is_a_byte() {
        let source = cs("s32 f(u8 *p) {\ns32 a;\ns32 b;\na = p[1];\nb = p[2];\nb = b + 1;\nif (a > 3) { return a; }\nreturn b;\n}\n");
        let mut d = load_plain(&source, &cs(TYPES), "f").unwrap();
        assert!(byte_locals(&mut d));
        let t: String = render(&source, &d).into_iter().collect();
        assert!(t.contains("u8 a;") && t.contains("s32 b;"), "{t}");
    }

    #[test]
    fn two_frame_cells_given_with_one_count_are_one_buffer() {
        let source = "void send(u16 *, u32);\nvoid f(u16 a) {\nu8 sp0[4];\nu8 sp4[0x1C];\nu16 *var_r2;\nvar_r2 = &sp0[0];\n*var_r2 = a;\nvar_r2 -= 2;\n*var_r2 = 3;\nsend(&sp0[0], 0x10U);\nvar_r2 = sp4;\n*var_r2 = 1;\n}\n";
        let source = cs(source);
        let mut d = load_plain(&source, &cs(TYPES), "f").unwrap();
        assert!(halfword_buffer(&mut d));
        plain_steps(&mut d);
        assert!(steps_in_elements(&mut d, "strh r0, [r2]\nsubs r2, #2\nstrh r1, [r2]"));
        let t: String = render(&source, &d).into_iter().collect();
        assert!(t.contains("u16 sp0[16];") && t.contains("&sp0[2]") && t.contains("var_r2 = var_r2 - 1;") && !t.contains("sp4"), "{t}");
        // the target steps by four bytes: the pointer's own two
        assert!(!steps_in_elements(&mut load_plain(&source, &cs(TYPES), "f").unwrap(), "subs r2, #4"));
    }

    #[test]
    fn the_smaller_of_two_is_one_expression() {
        let source = cs("typedef struct { u8 a; u8 b; } Two;\nvoid use(s32);\nvoid f(Two *p, u8 n) {\nu8 r;\nu8 t;\nu8 x;\nr = n;\nt = p->b;\nif (n > t) { r = t; }\nx = r;\nuse(x);\n}\n");
        let mut d = load_plain(&source, &cs(TYPES), "f").unwrap();
        smaller_of_two(&mut d);
        let t: String = render(&source, &d).into_iter().collect();
        assert!(t.contains("n > p->b ? p->b : n"), "{t}");
    }

    #[test]
    fn a_first_guard_is_put_in_scopes_only_when_it_leaves() {
        let guard = |tail: &str| {
            let source = cs(&format!("s32 g(void);\nvoid f(s32 a) {{\nif (g()) {{ a = 2;{tail} }}\ng();\n}}\n"));
            guard_in_scopes(&mut load_plain(&source, &cs(TYPES), "f").unwrap())
        };
        assert!(guard(" return;") && !guard(""));
    }

    #[test]
    fn a_mips_draft_without_a_loop_is_typed_too() {
        let source = "extern s32 D_80100000;\nvoid f(void *arg0, s32 arg1) {\n    void *temp_v0;\n\n    temp_v0 = *(void **) ((s8 *) arg0 + 0x6C);\n    if (*(u8 *) ((s8 *) temp_v0 + 0x3B) != 3) {\n        *(s32 *) ((s8 *) temp_v0 + 0x44) |= 0x20;\n        *(s32 *) ((s8 *) arg0 + 0x24) = D_80100000 + arg1;\n    }\n}\n";
        let asm = "lw $v0, 0x6c($a0)\nlbu $v1, 0x3b($v0)\nlw $v1, 0x44($v0)\nori $v1, $v1, 0x20\nsw $v1, 0x44($v0)\nsw $a1, 0x24($a0)\n";
        let made = variants(&cs(source), &cs("f"), &[], &cs(asm));
        assert!(REPAIR_META.archs.contains(&"mips"));
        assert!(made.iter().any(|t| { let t: String = t.1.iter().collect(); t.contains("arg0->") && t.contains("->unk44 |= 0x20;") }), "{:#?}", made.iter().map(|t| t.1.iter().collect::<String>()).collect::<Vec<_>>());
    }

    const OBJECT: &str = "typedef s32 M2C_UNK;\nextern u8 G;\nvoid use(M2C_UNK *);\ns32 more(void);\nvoid f(void *arg0) {\n    M2C_UNK sp28;\n    s8 sp3B;\n    f32 sp6C;\n    s32 spA0;\n    void *temp_v0;\n\n    temp_v0 = *(void **) ((s8 *) arg0 + 0x6C);\n    *(s32 *) ((s8 *) temp_v0 + 0x44) |= 0x20;\n    sp3B = (s8) G;\n    use(&sp28);\nloop_1:\n    sp6C += 1.0f;\n    use(&sp28);\n    if (more() != 0) {\n        goto loop_1;\n    }\n    *(s32 *) ((s8 *) arg0 + 0x24) = 7;\n    fill(&spA0);\n}\n";
    const OBJECT_ASM: &str = "lw $v0, 0x6c($a0)\nlw $v1, 0x44($v0)\nsb $v0, 0x3b($sp)\nswc1 $f0, 0x6c($sp)\nsw $a1, 0x24($a0)\n";

    #[test]
    fn a_member_of_a_stack_object_passed_on_keeps_its_stores() {
        let made = variants(&cs(OBJECT), &cs("f"), &cs(TYPES), &cs(OBJECT_ASM));
        assert!(!made.is_empty());
        for (_, t) in &made {
            let t: String = t.iter().collect();
            assert!(t.contains("sp3B = ") && t.contains("sp6C += 1.0f;"), "{t}");
        }
        // below the object nothing is a member of it
        let below = OBJECT.replace("sp3B", "sp1B");
        assert!(variants(&cs(&below), &cs("f"), &cs(TYPES), &cs(OBJECT_ASM)).iter().all(|(_, t)| !t.iter().collect::<String>().contains("sp1B")));
        let merged = super::super::record_view_merge::variants(&cs(OBJECT), &cs("f"), &cs(TYPES), &cs(OBJECT_ASM), &[]);
        assert!(!merged.is_empty());
        for (_, t) in &merged {
            let t: String = t.iter().collect();
            assert!(t.contains("sp3B = ") && t.contains("sp6C += 1.0f;"), "{t}");
        }
    }

    #[test]
    fn what_a_call_may_have_put_in_a_stack_object_is_not_known() {
        let source = cs("typedef s32 M2C_UNK;\nvoid use(M2C_UNK *);\nvoid put(s32);\nvoid f(void) {\n    M2C_UNK sp28;\n    s32 sp30;\n    sp30 = 1;\n    use(&sp28);\n    put(sp30);\n}\n");
        for pass in [known_values as fn(&mut Draft), one_constants, split_locals] {
            let mut d = load_plain(&source, &cs(TYPES), "f").unwrap();
            pass(&mut d);
            let t: String = render(&source, &d).into_iter().collect();
            assert!(t.contains("sp30 = 1;") && t.contains("put(sp30);"), "{t}");
        }
    }

    #[test]
    fn a_function_without_anything_to_type_is_left() {
        assert!(children("s32 f(s32 a) {\nreturn a + 1;\n}\n", "").is_empty());
    }
}
