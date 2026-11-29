"""Generators for tile_arm_chains (variants and each family): the table-lookup draft of tests/test_tile_arm_chains.py with random edits (arrays
that are not arrays, other shifts and loads, a loop after the zero arm, volatile, labels moved, locals renamed) and, for the arm-scope families, the
text `bank_index_first` writes."""
import random
from decomprepair import tile_arm_chains

SOURCE = '''#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
extern char D_80001000[];
extern char D_80002000[];

s32 cell(s32 arg0, s32 arg1, s32 arg2) {
    s32 temp_a2;
    s32 var_v0_3;
    u32 temp_t0;
    u8 var_v1;
    u8 *var_v0;
    void *temp_v1;
    void *var_v1_2;

    temp_a2 = arg2 & 0xFF;
    if (temp_a2 != 0xFF) {
        temp_t0 = arg0 & 0xFF;
        if (temp_t0 < 0x40U) {
            temp_v1 = ((arg1 & 0xFF) * 0x24) + ((temp_a2 * 0x240) + D_80001000) + (arg0 & 0x1F);
            var_v1 = M2C_FIELD(temp_v1, u8 *, 0x20);
            var_v0_3 = M2C_FIELD(temp_v1, u8 *, 0) << 7;
            goto block_19;
        }
        var_v1_2 = ((arg1 & 0xFF) * 0x24) + ((temp_a2 * 0x240) + D_80001000);
        temp_v1 = var_v1_2 + (arg0 & 0xFE);
        var_v1 = M2C_FIELD(temp_v1, u8 *, 1);
        var_v0_3 = M2C_FIELD(temp_v1, u8 *, 0) << 7;
        goto block_19;
    }
    temp_t0 = arg0 & 0xFF;
    if (temp_t0 < 0x40U) {
        temp_v1 = ((arg1 & 0xFF) * 0x24) + D_80002000 + (arg0 & 0x1F);
        var_v1 = M2C_FIELD(temp_v1, u8 *, 0x20);
        var_v0_3 = M2C_FIELD(temp_v1, u8 *, 0) << 7;
block_19:
        return var_v1 | var_v0_3;
    }
    if ((u32) ((arg0 - 0x60) & 0xFF) < 6U) {
        return 0;
    }
    var_v0 = ((arg1 & 0xFF) * 0x24) + D_80002000 + temp_t0;
    return *var_v0 << 7;
}
'''

EDITS = [("extern char D_80002000[];", "extern char D_80002000;"), ("extern char D_80001000[];", "extern char D_80001000;"), ("<< 7;", "<< 8;"),
         ("M2C_FIELD(temp_v1, u8 *, 0x20)", "M2C_FIELD(temp_v1, u8 *, 1)"), ("return 0;", "return 1;"), ("goto block_19;", "goto block_19;\n        use(1);"),
         ("u8 var_v1;", "volatile u8 var_v1;"), ("return *var_v0 << 7;", "while (temp_t0) { temp_t0 -= 1; }\n    return *var_v0 << 7;"),
         ("arg0 & 0xFF;\n        if", "arg0 & 0xFF;\n        use(arg0);\n        if"), ("temp_a2 * 0x240", "temp_a2 * 0x480"), ("block_19:", "block_20:"),
         ("temp_a2 != 0xFF", "temp_t0 != 0xFF"), ("u32 temp_t0;", "u32 temp_t0;\n    u32 temp_x;"), ("var_v1 | var_v0_3", "var_v1 + var_v0_3"),
         ("(arg0 & 0x1F)", "arg0"), ("D_80002000 + temp_t0", "D_80002000 + 4 + temp_t0"), ("temp_t0 = arg0 & 0xFF;\n    if", "temp_t0 = arg0 & 0xFF;\n    temp_x = 1;\n    if"),
         ("s32 cell(", "int cell("), ("arg0 & 0xFF", "arg0 & 0xFE"), ("var_v1_2 = ", "var_v1_2 = (u8 *)"), ("goto block_19;\n    }", "return 3;\n    }"),
         ("cell", "other")]


LABELS = '''s32 cell(s32 a, s32 b) {
    s32 x;
    s32 y;
    if (a) {
        x = 1;
        goto done;
    }
    if (a > 2) {
        x = 2;
        goto done;
    }
    x = 3;
    y = x;
    done:
    x = x + b;
    y = y + 1;
    out:
    return x;
}
'''


def late(rng, text):
    """A local first assigned after the first top-level `if` whose arm leaves, and (sometimes) the tested local assigned again."""
    text = text.replace("    s32 temp_a2;\n", "    s32 temp_a2;\n    s32 late;\n", 1)
    text = text.replace("    temp_t0 = arg0 & 0xFF;\n    if (temp_t0 < 0x40U) {", "    late = arg1 + 1;\n" + ("    temp_a2 = 2;\n" if rng.random() < .4 else "") + "    temp_t0 = arg0 & 0xFF;\n    if (temp_t0 < 0x40U) {", 1)
    return text.replace("D_80002000 + temp_t0;", "D_80002000 + temp_t0 + late;", 1)


def source(rng):
    if rng.random() < .25:
        text = LABELS
        for old, new in rng.sample([("x = 3;", "x = 3;\n    goto out;"), ("goto done;", "return 7;"), ("y = x;", "if (x) { y = 1; }"), ("x = x + b;", "x = foo(b);"), ("done:", "done: out2:"),
                                    ("out:\n    return x;", "out:\n    return x + y;"), ("s32 y;", "s32 y;\n    s32 z;")], rng.randint(0, 2)):
            text = text.replace(old, new, 1)
        return text
    text = SOURCE
    if rng.random() < .35:
        text = late(rng, text)
    for _ in range(rng.choice([0, 0, 1, 1, 2, 3])):
        old, new = rng.choice(EDITS)
        text = text.replace(old, new, 1)
    if rng.random() < .3:
        text = (tile_arm_chains.bank_index_first(text, "cell", rng.random() < .6) or text)
    if rng.random() < .1:
        text = text.replace("{", "{ ", 1)
    if rng.random() < .05:
        text = "s32 cell(void);\n" + text.split("s32 cell(", 1)[0] + "INCLUDE_ASM(s32, cell);\n"
    return text


def args(rng):
    return [source(rng), rng.choice(["cell"] * 30 + ["nope"])]


def args_scope(rng):
    return [source(rng), "cell", rng.random() < .5]


FUNCTIONS = {f"tile_arm_chains.{n}": args for n in ("variants", "bank_arm_scope", "table_arm_scope", "shared_return_split", "label_run_copy", "dead_local_reuse", "byte_entry_copy",
                                                   "load_shift_split", "zero_arm_inversion")}
FUNCTIONS["tile_arm_chains.bank_index_first"] = args_scope
