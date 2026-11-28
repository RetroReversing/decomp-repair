"""Generators for measured_two_list_allocation: m2c's guarded two-list allocation, with the target and candidate assembly
rows of the measured pair (and near misses: other offsets, names, extra reads, comments)."""
NAME = "func_80001234"
NUMS = ["0x10", "0x14", "16", "0x8", "4", "0x0A", "08", "0x1C"]


def _num(rng):
    return rng.choice(NUMS if rng.random() < .1 else NUMS[:5])


def variants(rng):
    first, second, off = _num(rng), _num(rng), _num(rng)
    if rng.random() < .7:
        second = first if rng.random() < .3 else second
    unlink, link, glob = rng.choice(["unlink", "list_remove"]), rng.choice(["link", "list_add"]), rng.choice(["D_80001000", "gList"])
    tfirst, tsecond, toff = (first, second, off) if rng.random() < .85 else (_num(rng), second, off)
    target = (f"lw $s0, {tfirst}($v0)\nmove $a2, $a0\nbnez $s0, .L1\nmove $s1, $zero\nlw $s0, {tsecond}($v0)\nbeqz $s0, .L2\nnop\n"
              f"move $a0, $s0\njal {unlink}\nsw $s0, ($a2)\nlui $a1, %hi({glob})\nlw $a1, %lo({glob})($a1)\nmove $a0, $s0\n"
              f"jal {link}\naddiu $a1, $a1, {toff}\nj .L3\nmove $v0, $s1")
    candidate = (f"lw $s0, {tfirst}($v0)\nmove $s1, $a0\nbnez $s0, .L1\nmove $a2, $zero\nlw $s0, {tsecond}($v0)\nbeqz $s0, .L2\nnop\n"
                 f"move $a0, $s0\njal {unlink if rng.random() < .93 else 'other'}\nmove $a1, $s1\nsw $s0, ($s1)")
    if rng.random() < .05:
        target = target.replace("move $a2, $a0", "move  $a2,  $a0\n\n")
    names = rng.sample(["cursor", "slow", "success", "result", "out", "prio", "x"], 6)
    cur, slow, suc, res, out, prio = names
    if rng.random() < .04:
        suc = res
    src_unlink = unlink if rng.random() < .96 else "zap"
    src = (f"M2C_UNK {src_unlink}(void *, void **);\n\ns32 {NAME}(void **{out}, s16 {prio}) {{\n    void *{cur};\n    void *{slow};\n"
           f"    s32 {suc};\n    s32 {res};\n\n    {cur} = M2C_FIELD({glob}, void **, {first});\n    {suc} = 0;\n"
           f"    if (({cur} != NULL) || ({cur} = M2C_FIELD({glob}, void **, {second}), ({cur} != NULL))) {{\n"
           f"        {src_unlink}({cur}, {out});\n        *{out} = {cur};\n        {link}({cur}, {glob} + {off});\n        return 0;\n    }}\n"
           f"    {slow} = M2C_FIELD({glob}, void **, 0x20);\n    {res} = 0;\n    if ({slow} != NULL) {{\n        do {{\n"
           f"            {suc} = 1;\n            {res} = {suc};\n        }} while ({slow} != NULL);\n    }}\n    return {res};\n}}\n")
    k = rng.random()
    if k < .04:
        src = src.replace("return 0;", "return 0; // done")
    elif k < .08:
        src = src.replace("    s32 " + res + ";", "    s32 " + res + ";\n    " + res + " = 3;")
    elif k < .11:
        src = "#define " + cur + " q\n" + src
    header = rng.choice(["", "", "", f"void {src_unlink}(void);", f"#define {glob} x\n"])
    rows = [[1, target if rng.random() < .96 else None, candidate]] if rng.random() < .1 else \
        [[1, line, None] for line in target.split("\n")] + [[2, None, line] for line in candidate.split("\n")]
    if rng.random() < .03:
        rows = []
    return [src, NAME if rng.random() < .97 else "other", header, rows]


FUNCTIONS = {"measured_two_list_allocation.variants": variants}
