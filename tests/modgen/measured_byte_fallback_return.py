"""Generators for measured_byte_fallback_return (tests/module_diff.py): the module's witness with breaks."""

BODY = '''s32 {fn}(s32 {arg}) {{
    s32 {tmp};
    s32 {res};
    if ((u32) (({arg} - {base}) & 0xFF) < {limit}) {{
        return ({arg} + {delta}) & 0xFF;
    }}
    {tmp} = {arg} & 0xFF;
    {res} = {rep};
    if ({tmp} != {key}) {{
        {res} = {tmp};
    }}
    return {res};
}}
'''


def lit(rng, n):
    return rng.choice([hex(n), str(n), hex(n).upper().replace("0X", "0x"), hex(n) + "U", str(n) + "u", "0" + str(n) if rng.random() < .03 else str(n)])


def variants(rng):
    nums = dict(base=0x41, limit=0x1b, delta=0x20, key=0x5c, rep=0x2f)
    if rng.random() < .15:
        nums[rng.choice(list(nums))] = rng.choice([7, 0, 0x100, 0x5d])
    src_nums = {k: lit(rng, v) if rng.random() < .4 else rng.choice([hex(v), str(v)]) for k, v in nums.items()}
    if rng.random() < .3:
        for k in ("base", "limit", "delta", "key", "rep"):
            src_nums[k] = hex(nums[k]).upper().replace("0X", "0x") if rng.random() < .5 else src_nums[k]
    arg, tmp, res = rng.choice([("ch", "byte", "result"), ("a", "b", "c"), ("a", "a", "c")])
    fn = "fold"
    source = BODY.format(fn=fn if rng.random() < .97 else "other", arg=arg, tmp=tmp, res=res, **src_nums)
    if rng.random() < .1:
        source = rng.choice([source.replace("s32 " + tmp, "volatile s32 " + tmp), source.replace("return " + res, "touch(); return " + res),
                             "/* c */" + source, source.replace("0xFF", "0Xff", 1), "#define %s 1\n" % arg + source])
    t_rows = [f"addiu $v0, $a0, -{hex(nums['base'])}", "andi $v0, $v0, 0xff", f"sltiu $v0, $v0, {hex(nums['limit'])}", "beqz $v0, 0x20",
              "move $v1, $a0", f"addiu $v0, $a0, {hex(nums['delta'])}", "j fold+0x34", "andi $v0, $v0, 0xff", "andi $a0, $v1, 0xff",
              f"addiu $v1, $zero, {hex(nums['key'])}", "beq $a0, $v1, 0x34", f"addiu $v0, $zero, {hex(nums['rep'])}", "move $v0, $a0"]
    c_rows = t_rows[:4] + [t_rows[5], t_rows[6]]
    if rng.random() < .1:
        c_rows[2] = "sltiu $v0, $v0, 0x1c"
    if rng.random() < .08:
        t_rows[3] = "bne $v0, $zero, 4"
    if rng.random() < .01:
        t_rows[0] = "addiu $v0, $a0, -010"
    if rng.random() < .08:
        c_rows[0] = "addiu    $v0,  $a0, -0x41"
    rows = [[rng.choice(["r", ""]), t_rows[i] if i < len(t_rows) else "", c_rows[i] if i < len(c_rows) else ""] for i in range(len(t_rows))]
    header = rng.choice(["", "", "#define fold2 1\n", "#define %s 3\n" % rng.choice([arg, tmp, "zz"])])
    return [source, "fold", header, rows]


FUNCTIONS = {"measured_byte_fallback_return.variants": variants}
