"""Generators for scheduling_scope: display-list style functions with a trailing run of plain statements and a final call."""
from decomprepair import scheduling_scope as _m

HEADER = """extern s32 D_8010A4D8;
extern void *D_80109CB8;
extern void *sDisplayListCursor;
extern void *sRenderState;
extern volatile s32 vg;
extern const s32 cg;
s32 func_80034928();
"""

RUNS = [
    "((S *)D_80109CB8)->value = 0xDF000000;", "((S *)D_80109CB8 + 1)->value = 0;", "((S *)sDisplayListCursor)->value = 0xDE000000;",
    "M2C_FIELD(sDisplayListCursor, s32 *, 4) = (s32) M2C_FIELD(sRenderState, s32 *, 0x1A60);", "D_80109CB8 += 8;", "temp_a2 = sDisplayListCursor + 8;",
    "sDisplayListCursor = temp_a2;", "x = y + 1;", "y = x;", "*(s16 *)((char *)p + 4) = 1;", "*(s8 *)((char *)p + 6) = 2;", "*(u16 *)((char *)p + 2) = 3;",
    "*(u8 *)((char *)p + 8) = 4;", "t = (a < b);", "t = (s32)(a >= b);", "if (a) { x = 1; }", "label:", "{ x = 2; }", "s32 q = 3;",
]
CALLS = ["func_80034928(arg0, D_8010A4D8, temp_a2);", "func_80034928(arg0, D_8010A4D8);", "func_80034928(D_8010A4D8, sRenderState, vg);", "func_80034928(arg0, 2);", "x = y;", "func_80034928();", "func_80034928(D_8010A4D8, cg);"]


def args(rng):
    stmts = ["func_80034928(arg0, 2);"] if rng.random() < .7 else []
    stmts += [rng.choice(RUNS) for _ in range(rng.randint(0, 7))]
    if rng.random() < .9:
        stmts.append(rng.choice(CALLS))
    decls = "    void *temp_a2;\n    s32 x, y, t, a, b;\n    void *p;\n"
    src = HEADER + "void f(s32 arg0) {\n" + decls + "".join(f"    {s}\n" for s in stmts) + "}\n"
    if rng.random() < .08:
        src = src.replace("{\n", "{\n#if 1\n", 1)
    if rng.random() < .06:
        src = src.replace("temp_a2 =", "volatile s32 w; temp_a2 =", 1)
    if rng.random() < .05:
        src = src.replace("extern s32 D_8010A4D8;", "extern volatile s32 D_8010A4D8;")
    if rng.random() < .05:
        src = src.replace("repair", "repair")  # no-op
    if rng.random() < .1:
        src = src.replace("func_80034928(", "func_80034928(repair_scope_1, ", 1)
    arch = rng.choice(["mips"] * 30 + ["ppc", None])
    return [src, "f" if rng.random() < .97 else "g", arch, "", ""]


FUNCTIONS = {"scheduling_scope.variants": args}
