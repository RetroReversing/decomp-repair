"""Generators for cast_reads_narrow: m2c drafts with a word local written whole and read through `(s16) angle`, several locals,
and spoilers (a bare read, `&angle`, two cast types, array or call use, an initialiser, `#`, comments)."""
from . import common

TYPES = ["u32", "s32", "int", "signed int", "unsigned int", "unsigned", "s32", "u32"]
CASTS = ["s16", "u16", "s8", "u8"]
WRITES = ["{v} = next() >> 3;", "{v} += 2;", "{v}++;", "++{v};", "{v}--;", "--{v};", "{v} &= 0xFF;", "{v} = {v} << 1;", "{v} |= 1;", "{v} ^= 4;", "if (x) {v} = 1;", "else {v} = 2;", "{v} == 3;", "{v} *= 2;", "{v} <<= 1;"]
READS = ["sine(({c}) {v});", "x = ({c}){v};", "y = ({c}) {v} + 1;", "z = ({c}) {v}[0];", "w = ({c}) {v}++;", "f(({c}) {v}, ({c})  {v});", "g(({c}){v}.a);", "h(({c}) {v}(1));"]
SPOIL = ["q = {v};", "p = &{v};", "r = ({v}) + 1;", "t = {v} > 0;", "if ({v}) a();", "s = ({o}) {v};"]


def local(rng, v, c):
    decl = f"    {rng.choice(TYPES)} {v};" if rng.random() < .92 else f"    {rng.choice(TYPES)} {v} = 0;"
    lines = [decl]
    n = rng.randint(1, 3)
    for _ in range(n):
        lines.append("    " + rng.choice(WRITES[:8] if rng.random() < .8 else WRITES).format(v=v))
        lines.append("    " + rng.choice(READS[:3] if rng.random() < .75 else READS).format(v=v, c=c))
    if rng.random() < .15:
        lines.append("    " + rng.choice(SPOIL).format(v=v, o=rng.choice(CASTS)))
    return lines


def args(rng):
    parts = []
    for v in rng.sample(["angle", "idx", "count", "tmp"], rng.randint(1, 3)):
        parts += local(rng, v, rng.choice(CASTS if rng.random() < .3 else CASTS[:1]))
    if rng.random() < .1:
        parts.insert(rng.randint(0, len(parts)), "    " + rng.choice(["#if 1", "/* ({c}) angle */", "// (s16) angle", "asm(\"nop\");", common.c_text(rng, 3)]))
    if rng.random() < .1:
        parts.insert(1, "    s16 angle;")
    name = rng.choice(["func", "func", "func", "other"])
    return [f"void func(s32 a) {{\n" + "\n".join(parts) + "\n}\n", name]


FUNCTIONS = {"cast_reads_narrow.variants": args}
