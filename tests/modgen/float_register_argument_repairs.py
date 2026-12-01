"""Generators for float_register_argument_repairs: target assembly that loads a float into $f12 before `jal callee`, and C whose
callee is declared without parameters and called with none."""
HI = [0x4270, 0x3F80, 0x4120, 0x42C8, 0x3F00, 0x437A, 0x0000, 0x7F80, 0x0001, 0x3DCC, 0x4B18]
LO = [0, 0, 0, 0xCCCD, 0x126F, 0x1]


class Asm:
    def __init__(self):
        self.n = 0
        self.rows = []

    def add(self, text):
        a = 0x80001000 + 4 * self.n
        self.rows.append(f"/* {self.n * 4 + 0x1000:X} {a:08X} {self.n:08X} */ {text}")
        self.n += 1


def asm_for(rng, callees, k):
    a = Asm()
    for callee in callees:
        for _ in range(k.get(callee, 1)):
            hi, lo = rng.choice(HI), rng.choice(LO)
            reg = rng.choice(["at", "at", "t0"])
            style = rng.random()
            if style < .7:
                a.add(f"lui ${reg}, {hex(hi)}")
            elif style < .85:
                a.add(f"lui ${reg}, ({hex(hi << 16)} >> 16)")
            else:
                a.add(f"lui ${reg}, {hi}")
            if lo:
                if rng.random() < .5:
                    a.add(f"ori ${reg}, ${reg}, {hex(lo)}")
                else:
                    a.add(f"ori ${reg}, ${reg}, ({hex(hi << 16 | lo)} & 0xFFFF)")
            for _ in range(rng.choice([0, 0, 1, 3, 13])):
                a.add(rng.choice(["nop", "addiu $sp, $sp, -0x18", "sw $ra, 0x14($sp)", "move $a0, $zero"]))
            a.add(f"mtc1 ${reg}, ${rng.choice(['f12', 'f12', 'fa0', 'f14'])}")
            if rng.random() < .1:
                a.add("jal other")
            a.add(f"jal {callee}")
            a.add("nop")
    if rng.random() < .1:
        a.rows[rng.randrange(len(a.rows))] = "garbage line"
    return "\n".join(a.rows) + "\n"


def args(rng):
    callees = rng.sample(["g", "func_80001000", "setspeed"], rng.randint(1, 2))
    name = rng.choice(["f", "f", "f", callees[0]])
    counts = {c: rng.choice([1, 1, 2, 3]) for c in callees}
    protos = []
    for c in callees:
        p = rng.choice([f"void {c}(void);", f"void {c}();", f"extern void {c}( void );", f"s32 * {c}()  ;", f"void {c}(s32 a);"] if rng.random() < .15 else [f"void {c}(void);", f"void {c}();"])
        protos.append(p)
    if rng.random() < .05:
        protos.append(protos[0])
    body = []
    for c in callees:
        for _ in range(counts[c] if rng.random() < .9 else rng.randint(1, 3)):
            body.append(rng.choice([f"    {c}();", f"    {c}(void);", f"    {c}( );", f"    x = {c}();", f"    {c}(1);" if rng.random() < .1 else f"    {c}();"]))
    rng.shuffle(body)
    src = "\n".join(protos) + f"\nvoid {name}(void)\n{{\n" + "\n".join(body) + "\n}\n"
    asm = asm_for(rng, callees, counts)
    flags = rng.choice([[], [], ["-mgp32"], ["-mabi=32"], ["-mips2"], ["-mgp32", "-meb"], ["-mabi=eabi"]])
    return [src, name if rng.random() < .95 else "nope", asm, flags]


def calls_args(rng):
    callees = rng.sample(["g", "func_80001000", "setspeed"], rng.randint(1, 2))
    return [asm_for(rng, callees, {c: rng.choice([1, 2]) for c in callees})]


FUNCTIONS = {"float_register_argument_repairs.variants": args, "float_register_argument_repairs.float_calls": calls_args}
