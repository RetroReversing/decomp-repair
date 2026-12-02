"""Generators for mask_local_retype (tests/module_diff.py): locals set only from `E & 0xFF`, and unmasked byte locals."""

ASMS = ["", "", "andi       $a0, $a0, 0xFF\nsh         $a0, 0x0($at)\n", "andi $a0, $a0, 0xFFFF\n", "andi $a0, $a0, 255\n",
        "andi $v0, $v0, 0xFF\nandi $v1, $v1, 0xFFFF\n", "addu $a0, $a0, $a1\n", "andi $a0, $a0, 0x7\n", "andi $a0, $a0, 0xFF\n"] + ["andi $a0, $a0, 0xFF\n", "andi $a0, $a0, 0xFFFF\n"] * 3 + ["andi $a0, $a0, 0377\n"]


def assignment(rng, var, kind, mask=None):
    mask = mask or rng.choice(["0xFF", "0xFF", "0xFF", "0xFF", "0xFFFF", "0xFFFF", "0xff", "255", "65535", "0xFFu", "6", "0xFFFFFF", "0x0FF"])
    rhs = rng.choice(["((u32) ~(gA - gB) >> 0x1F)", "gA", "gA + gB", "f(gA)", "arr[1]", "(gA >> 3)", "a", "gA - 1"])
    if rng.random() < .93:
        return rng.choice([f"    {var} = {rhs} & {mask};"] * 6 + [f"    {var} = {mask} & {rhs};"])
    return rng.choice([f"    {var} = {rhs} & {mask};"] * 5 + [f"    {var} = {mask} & {rhs};", f"    {var} = {rhs};", f"    {var} = {rhs} & gA;",
                                                              f"    {var} == 1;", f"    {var}   =  gB;", f"    {var} += 1;", f"    g(&{var});", f"    {var}++;",
                                                              f"    {var}[2] = 1;", f"    x = &{var};", f"    {var} = {rhs}\n        & {mask};",
                                                              f"    {var} = gA && {mask};"])


def args(rng):
    kind = rng.choice(["s16", "s32", "u32", "int", "u8", "u16", "unsigned char", "unsigned short", "register s16", "s16", "s32", "u8", "u16", "volatile s16", "s16 *", "f32", "unsigned int", "char"])
    global MASK
    MASK = rng.choice(["0xFF", "0xFF", "0xFFFF", "255", "0xff", "0xFFu"]) if rng.random() < .85 else None
    var = rng.choice(["flag", "flag", "t"])
    other = rng.choice(["slot", "t2", "flag2"])
    okind = rng.choice(["s32", "s16", "u8", "u16"])
    decls = f"    {kind} {var};\n    {okind} {other};\n"
    if rng.random() < .08:
        decls += f"    {kind} {var};\n"
    body = [assignment(rng, var, kind, MASK) for _ in range(rng.choice([1, 1, 2, 3]))]
    if rng.random() < .3:
        body += [assignment(rng, other, okind) for _ in range(rng.choice([1, 2]))]
    use = [f"    gOut[{other}] = {var};", f"    g({var});", f"    gOut[{other}] = {var};", f"    g({var});", f"    if ({var}) {{ {var} = 1; }}", f"    x = {var} & 0xFF;"]
    body += [rng.choice(use) for _ in range(rng.choice([0, 1, 2]))]
    rng.shuffle(body) if rng.random() < .2 else None
    param = rng.choice(["void", "void", f"s32 {var}", "s32 a"])
    src = f"extern s32 gA;\nextern s32 gB;\n\nvoid f({param}) {{\n{decls}\n" + "\n".join(body) + "\n}\n"
    asm = rng.choice(ASMS)
    if MASK and rng.random() < .75:
        asm = f"andi $a0, $a0, {'0xFFFF' if MASK == '0xFFFF' else '0xFF'}\n"
    return [src, rng.choice(["f"] * 20 + ["g"]), asm]


FUNCTIONS = {"mask_local_retype.variants": args}
