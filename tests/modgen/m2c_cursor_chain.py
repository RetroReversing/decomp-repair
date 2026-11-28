"""Generators for m2c_cursor_chain: the draft's byte-stepped cursor chain with variations of count, steps and declarations."""


def args(rng):
    n = rng.choice([2, 3, 4, 4, 4, 5])
    cur = rng.choice(["var_a2", "p"])
    names = [chr(97 + i) for i in range(n)]
    ty = rng.choice(["s32", "s32", "s32", "u32", "f32", "int", "s16"])
    decls = f"    {ty} *{cur};\n" + "".join(f"    {ty} {x};\n" for x in names)
    temps = [f"temp_{i}" for i in range(1, n - 1)]
    tdecl = rng.choice(["void"] * 9 + ["s32"])
    decls += "".join(f"    {tdecl} *{t};\n" if rng.random() < .97 else f"    {tdecl} {t};\n" for t in temps)
    wordy = rng.choice(["s32 *", "s32 *", "u32 *", "f32 *", "M2C_UNK *"])
    body = f"        {names[0]} = M2C_FIELD({cur}, {wordy}, 0);\n" if rng.random() < .85 else f"        {names[0]} = *{cur};\n"
    for i in range(1, n):
        prev = cur if i == 1 else temps[i - 2]
        if i <= n - 2:
            body += f"        {temps[i - 1]} = {prev} + {rng.choice(['4'] * 12 + ['0x4', '8', '4u'])};\n"
        body += f"        {names[i]} = M2C_FIELD({prev}, {wordy}, {rng.choice(['4'] * 14 + ['0x4', '8'])});\n"
    last = temps[-1] if temps else cur
    step = rng.choice(["{t} + 4 + 4", "{t} + 4 + 4", "{t} + 4 + 0x4", "{t} + 4", "{t} + 8", "{t} + 4u + 4"])
    body += f"        {cur} = {step.format(t=last)};\n"
    body += rng.choice(["        g(" + ", ".join(names) + ");\n", "        g(" + ", ".join(names[:-1] + [temps[0] if temps else 'a']) + ");\n", ""])
    src = f"void f(void) {{\n{decls}\n    {cur} = &D_80100000;\n    do {{\n{body}    }} while ({cur} != &D_80100100);\n}}\n"
    if rng.random() < .1:
        src = src.replace("    do {", "    do {\n        " + rng.choice(["x = 1;", "p++;"]), 1)
    if rng.random() < .05:
        src = src.replace(" + 4;", " + 04;", 1)
    return [src, "f" if rng.random() < .96 else "g"]


FUNCTIONS = {"m2c_cursor_chain.variants": args}
