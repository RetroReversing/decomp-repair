"""Generators for skipped_register_parameter (tests/module_diff.py): drafts whose leading/middle `argN` is missing, with MIPS passing the skipped registers."""
from argument_passthrough_to_callees import asm as passthrough_asm

CALLEES = ["func_80024130", "func_80023E58", "func_80025000", "helper"]


def args(rng):
    callees = rng.sample(CALLEES, 2)
    sig = rng.choice(["s32 arg1", "void *arg1, s32 *arg2", "s32 arg2", "s32 arg0, s32 arg2", "s32 arg1, s32 arg3", "s32 arg0, s32 arg1", "s32 arg2, s32 arg1",
                      "f32 arg1", "f32 *arg1", "u8 *arg1,s32  arg2", "unsigned int arg1", "const char *arg2", "s32 a", "", "void", "s32 arg5", "s32 arg1,\n s32 arg2",
                      "s32 arg1, s32 arg02", "s32 arg3"])
    c1 = rng.choice(["{0}()", "{0}()", "{0}( )", "{0}(1)"]).format(callees[0])
    c2 = rng.choice(["{0}()", "{0}()"]).format(callees[1])
    first = "arg1" if "arg1" in sig else "arg2"
    reads = rng.choice(["", "", "", f"    {first} = 1;\n", "    arg0 = 3;\n"])
    body = f"{reads}    {c1};\n    {c2};\n"
    if rng.random() < .1:
        body = body.replace("    ", "    sizeof(1); ", 1)
    decl = ""
    for c in callees:
        decl += rng.choice([f"void {c}();\n", f"void {c}();\n", f"void {c}(s32);\n", f"void {c}(void);\n", ""])
    src = "typedef int s32;\n\n" + decl + f"\ns32 func_800242A8({sig}) {{\n{body}}}\n"
    header = rng.choice(["", "", f"void {callees[0]}(s32 a);\n", f"extern void {callees[1]}();\n"])
    asm = passthrough_asm(rng, callees) if rng.random() < .8 else rng.choice([None, ""])
    return [src, rng.choice(["func_800242A8"] * 25 + ["nope"]), header, asm, rng.choice(["mips", "mips", "mips", None, "arm"])]


FUNCTIONS = {"skipped_register_parameter.variants": args}
