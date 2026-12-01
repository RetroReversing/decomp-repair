"""Generators for measured_loop_key_copy (tests/module_diff.py): goto loops comparing a once-read parameter, with target/candidate rows that show the branch on that argument register."""

HEADERS = ["typedef signed int s32; typedef unsigned int u32;"] * 8 + ["typedef signed int s32; typedef unsigned int u32;", "typedef signed int s32; typedef unsigned int u32;", "typedef signed int s32; typedef unsigned int u32;",
           "typedef long s32; typedef unsigned int u32;", "typedef signed int s32; typedef signed int s32;", "typedef signed int s32;",
           "typedef signed int s32; typedef unsigned int u32;\n#define hidden(x) (x)", "typedef signed int s32; typedef unsigned int u32;\n#define LIM 4",
           "typedef signed int s32; typedef unsigned int u32;\n#define LIM(x) 4",
           "typedef signed int s32; typedef unsigned int u32;\n#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8*)(expr)+(offset)))",
           "typedef signed int s32; typedef unsigned int u32;\n#define M2C_FIELD(e, t, o) 0", "typedef volatile int s32; typedef unsigned int u32;", ""]
FLAGS = [["-mgp32"]] * 6 + [["-mgp32"], ["-mgp32"], ["-mabi=32"], ["-mgp32", "-mabi=64"], ["-mips3"], [], ["-mgp32", "-mabi=eabi"]]
PTYPES = ["s32", "u32", "int", "unsigned int", "void *", "char *", "u8 *", "float", "s16 *"]


def args(rng):
    n = rng.choice([3, 3, 4, 4, 5] + [2])
    names = ["records", "count", "key", "value", "extra"][:n]
    types = ["void *"] + [rng.choice(["s32", "s32", "s32", "u32", "int", "unsigned int"]) if rng.random() < .9 else rng.choice(PTYPES) for _ in range(n - 1)]
    sig = ", ".join(f"{t}{'' if t.endswith('*') else ' '}{nm}" for t, nm in zip(types, names)) if rng.random() < .97 else "void"
    key = rng.choice(names[2:] if n > 2 and rng.random() < .9 else names[1:] if rng.random() < .9 else names)
    assigned = names[-1] if names[-1] != key or rng.random() < .1 else "0"
    cmp_ = rng.choice(["!="] * 6 + ["==", "<", ">=", "<<"])
    cond = f"*(s32 *)records {cmp_} {key}"
    cond = rng.choice([cond] * 12 + [f"{cond} + 1", f"*(s32 *)records != {key}++", f"*(s32 *)records != hidden({key})", f"*(s32 *)records != LIM + {key}", f"*(s32 *)&{key} != 3", f"*(s32 *)records != (&{key} != 0)"])
    label = rng.choice(["loop", "loop", "top"])
    back = rng.choice([label] * 12 + ["other"])
    extra_use = rng.choice([""] * 8 + [f"    {names[-1]} = 3;\n", f"    use({key});\n"])
    src = (f"void f({sig}) {{\n    s32 i;\n{extra_use}    i = 0;\n{label}:\n    if ({cond}) {{\n        i += 1;\n    }} else {{\n"
           f"        *(s32 *)records = {assigned};\n    }}\n    records = (char *)records + 12;\n    if (i < count) {{\n        goto {back};\n    }}\n}}\n")
    if rng.random() < .05:
        src = src.replace("s32 i;", "s32 i;\n    volatile int v;")
    idx = names.index(key) if rng.random() < .85 else rng.randrange(n)
    reg = f"$a{idx}"
    rows = [["r", "move $a1, $v1", "move $t0, $v1"], ["r", "move $t0, $zero", "move $a0, $zero"],
            [" ", rng.choice([f"bnel $v0, {reg}, 80", f"bne {reg}, $v0, 80", f"beql $v0, {reg}, 4", f"bnel $v0, $a9, 80"] if rng.random() < .3 else [f"bnel $v0, {reg}, 80"]), ""]]
    rows[2][2] = rows[2][1] if rng.random() < .9 else "nop"
    if rng.random() < .1:
        rows = rows[:2] if rng.random() < .5 else [["r", "nop", "nop"]] + rows[1:]
    rows = [tuple(r) for r in rows]
    return [src, "f" if rng.random() < .96 else "g", rng.choice(HEADERS), rows, rng.choice(FLAGS)]


FUNCTIONS = {"measured_loop_key_copy.variants": args}
