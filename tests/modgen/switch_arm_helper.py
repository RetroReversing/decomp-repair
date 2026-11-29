"""Generators for switch_arm_helper: sound-sequence-interpreter style switch arms that differ in constants, with spoilers."""
NAME = "tick"


def arm(rng, idx, suffix, consts, with_default_tail=True):
    bit, off1, off2 = consts
    return (f"    case {idx}:\n"
            f"      flags_{suffix} = *((s32 *) (voice + 0x24));\n"
            f"      n_{suffix} = voice[{off1}];\n"
            f"      if ((!(flags_{suffix} & {bit}) | (gArg == 0)) != 0)\n"
            f"      {{\n"
            f"        *((s32 *) (voice + 0x24)) = flags_{suffix} | {bit};\n"
            f"        voice[{off1}] = 0;\n"
            f"      }}\n"
            f"      voice[{off2} + n_{suffix}] = mark({bit});\n"
            f"      {rng.choice(['goto done;'] * 4 + ['break;'])}\n")


def args(rng):
    n = rng.randint(2, 5)
    suffixes = ["a", "b", "c", "d", "e"][:n]
    bits = ["0x200000", "0x400000", "0x800000", "0x1000000", "0x2000000"]
    offs = ["0xD4", "0xE6", "0x10A", "0x11C", "0x12E"]
    offs2 = ["0xC4", "0xD6", "0xFA", "0x10C", "0x11E"]
    decls = "".join(f"  s32 flags_{s};\n  u8 n_{s};\n" for s in suffixes)
    if rng.random() < .15:
        decls = decls.replace("  u8 n_b;\n", "  u8 n_b, n_x;\n")
    if rng.random() < .1:
        decls += "  s32 flags_a;\n" if False else ""
    arms = ""
    for i, s in enumerate(suffixes):
        consts = (bits[i] if rng.random() > .08 else bits[0], offs[i], offs2[i] if rng.random() > .1 else offs2[0])
        a = arm(rng, i + 1, s, consts)
        if rng.random() < .08:
            a = a.replace("mark(", "mark2(", 1)
        if rng.random() < .06:
            a = a.replace("goto done;", "result = 2; goto done;")
        if rng.random() < .05:
            a = a.replace("      goto done;", "      return;")
        if rng.random() < .04:
            a = a.replace(" = 0;\n      }", " = 0;\n      }\n      x: ;")
        arms += a
    if rng.random() < .5:
        arms += "    case 9:\n      result = 1;\n      break;\n"
    if rng.random() < .3:
        arms += "    default:\n      result = 0;\n      break;\n"
    head = rng.choice(["char *voice, s32 op", "char *voice, s32 op", "char * voice, s32 op", "void"])
    if head == "void":
        sig = f"void {NAME}(void)"
        decls += "  char *voice;\n  s32 op;\n"
    else:
        sig = f"void {NAME}({head})"
    src = (f"typedef unsigned char u8;\ntypedef int s32;\nextern u8 gArg;\ns32 mark(s32);\n\n{sig}\n{{\n{decls}  s32 result;\n"
           f"  switch (op)\n  {{\n{arms}  }}\n  done:\n  return;\n}}\n")
    if rng.random() < .1:
        src = src.replace("voice[0xD4]", "voice[0xd4]", 1)
    if rng.random() < .08:
        src = src.replace("gArg == 0", "gArg == 1", 1)
    if rng.random() < .06:
        src = src.replace(f"void {NAME}", f"static inline void {NAME}_arm_1(void) {{}}\nvoid {NAME}", 1)
    if rng.random() < .05:
        src = src.replace(" * 1", " ")
    return [src, rng.choice([NAME] * 20 + ["zz"])]


FUNCTIONS = {"switch_arm_helper.variants": args}
