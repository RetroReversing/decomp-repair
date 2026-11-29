"""Generators for argument_mask_repairs: `void f(s32 a, u32 b) { ... loop: ... (a & 0xFF) ... goto loop; }` with typedef headers, parameter
spellings, masks (hex, decimal, octal-looking, huge), writes/address-taken/shadow forms and header macros that make it refuse."""
HEADERS = ["typedef int s32;\ntypedef unsigned int u32;\n"] * 8 + ["", "typedef int s32;\ntypedef unsigned int u32;\n#define N 4\n", "typedef long s32;\ntypedef unsigned int u32;\n",
           "typedef int s32;\ntypedef unsigned int u32;\n#define a 0\n", "typedef int s32;\ntypedef unsigned int u32;\n#define STEP(x) ((x) + 1)\n",
           "typedef int s32;\ntypedef unsigned int u32;\n#define MASK 0xFF\n", "typedef int s32;\ntypedef volatile unsigned int u32;\n", "typedef signed int s32;\ntypedef unsigned int u32;\n",
           "typedef int s32;\ntypedef int s32;\ntypedef unsigned int u32;\n", "typedef int s32;\ntypedef unsigned int u32;\n#define NULL ((void *)0)\n", "typedef int s32;\ntypedef unsigned int u32;\n#define Q \\\n  1\n"]
MASKS = ["0xFF", "0xFF", "255", "0x7fffffff", "0xFFFFFFFF", "0", "0x0", "017", "0xff00", "65535", "2147483648", "0x" + "F" * 40, "1" + "0" * 4305, "0X1F"]


def source(rng):
    types = rng.choice(["int", "s32", "u32", "unsigned int", "signed int", "s32", "u32"])
    n = rng.choice([1, 1, 2, 3])
    names = rng.sample(["a", "b", "c"], n)
    ptypes = [rng.choice(["int", "s32", "u32", "unsigned int", "signed int", types]) for _ in names]
    params = ", ".join(f"{t} {x}" for t, x in zip(ptypes, names))
    if rng.random() < .04:
        params = rng.choice(["void", "", "int *p", "const s32 a", "s32 a, char c", "int  a ,  s32 b", "s32 a,"])
    tgt = names[0]
    mask = rng.choice(MASKS) if rng.random() < .35 else "0xFF"
    lines = [f"void {rng.choice(['f', 'f', 'f', 'g'])}({params}) {{", "    s32 x;"]
    if rng.random() < .1:
        lines.append(rng.choice(["    s32 y = 1;", "    int *q;", f"    int {tgt};", "    volatile int v;", "    const int k = 1;"]))
    lines.append("    x = 0;")
    if rng.random() < .05:
        lines.append("    " + rng.choice(["case 1:", "default:", "switch (x) { case 1: break; }"]))
    label = "loop" if rng.random() < .93 else rng.choice(["again", "case", "default"])
    lines.append(f"{label}:")
    for _ in range(rng.randint(1, 3)):
        m = mask if rng.random() < .6 else rng.choice(MASKS)
        lines.append("    " + rng.choice([f"x += ({tgt} & {m});", f"use(({tgt} & {m}), x);", f"x = x + ({tgt} & {m}) + 1;", f"x = ({tgt} & {m});", f"x = {tgt} & {m};"]))
    if rng.random() < .1:
        lines.append("    " + rng.choice([f"{tgt}++;", f"{tgt} = x;", f"{tgt} >>= 1;", f"use(&{tgt});", f"x = ({tgt}) = 1;", f"--{tgt};", f"{tgt} == x;"]))
    jump = label if rng.random() < .95 else "other"
    lines.append(f"    if (x < 10) goto {jump};")
    if rng.random() < .06:
        lines.append(f"    goto {label};")
    if rng.random() < .06:
        lines.append(f"    {rng.choice(['a', 'b', 'c'])}:")
    lines.append("}")
    if rng.random() < .05:
        lines.insert(1, "#define Z 1")
    return "\n".join(lines) + "\n"


def args(rng):
    a = [source(rng), rng.choice(["f"] * 12 + ["g"])]
    if rng.random() < .92:
        a.append(rng.choice(HEADERS))
    return a


FUNCTIONS = {"argument_mask_repairs.variants": args}
