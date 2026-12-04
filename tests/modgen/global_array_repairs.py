"""Generators for global_array_repairs: extern globals (word, byte table, scalar, flag) of every declared type and a function reading them in the
shapes each family looks for (scaled index, `&T`, `*(T + i)`, `x = D_;`, call arguments, conditions, volatile casts)."""
G = ["D_801FAE30", "D_8011F2F0", "D_8011F2FC", "D_41CF00", "D_425610"]
DECLS = ["extern M2C_UNK {n};", "extern s32 {n};", "extern u32 {n};", "extern f32 {n};", "extern char {n}[];", "extern u8 {n}[];", "extern s8 {n}[];", "extern s16 {n};", "extern u16 {n};",
         "extern u8 {n};", "extern char {n};", "extern volatile char {n}[];", "extern s8 {n};", "extern  s32  {n} ;", "extern M2C_UNK {n};"]
USES = ["return *(&{n} + (((arg0 + 0x5A) & 0xFF) * 4));", "return *(&{n} + ((arg0 * 4)));", "return *(&{n} + (arg0 * 8));", "g({n});", "x = {n};", "{n} = 1;", "return ((arg0 & 0xFFFF) * 0x64) + &{n};",
        "p = &{n};", "return *({n} + arg0);", "return (*({n} + ((a & 0xFFFF) * 0x64)) & 0xFFF) | (b * ({n} + 4));", "call(0, {n}, 1);", "if ({n}) {{ p->b = 2; }}",
        "if (*(volatile u8 *)&{n}) {{ p->c = 3; }}", "{n}++;", "++{n};", "y = {n} + 1;", "y = !{n};", "return {n} == 3;", "y = {n} ? 1 : 2;", "z = ({n});", "x = {n} ;", "y = {n} && p;",
        "q(&{n});", "*({n} + t) = *({n} + t) | 0x20;", "y = {n} + {n};", "x = *(&{n} + ((arg0 * 4)));", "y = -{n};", "y = a - {n};"]


def source(rng):
    names = rng.sample(G, rng.randint(1, 3))
    lines = [rng.choice(DECLS).format(n=n) for n in names]
    if rng.random() < .5:
        lines.append("")
    body = []
    for _ in range(rng.randint(1, 4)):
        body.append("    " + rng.choice(USES).format(n=rng.choice(names)))
    fn = ["s32 f(s32 arg0, s32 a, s32 b) {"] + body + ["}"]
    out = lines + fn
    if rng.random() < .3:
        out.append("int g(void) { return %s; }" % rng.choice(names))
    if rng.random() < .1:
        out.insert(0, "/* extern s32 D_801FAE30; */")
    return "\n".join(out) + "\n"


def variants(rng):
    return [source(rng), rng.choice(["f"] * 14 + ["zz"])]


FUNCTIONS = {"global_array_repairs.variants": variants}
