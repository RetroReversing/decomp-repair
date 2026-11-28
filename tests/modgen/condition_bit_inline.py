"""Generators for condition_bit_inline (tests/module_diff.py): m2c's `var_condition_bit = cmp; ... if (var_condition_bit)` shapes."""
NAME = "run"

EXPRS = ["var_fs0 > 0.0f", "var_fs0 > 0.0f", "a < b", "foo(a) > 1", "x == y", "p->f < 2.0f", "a ? b : c", "x[1] > 0", "i++ < 3", "a & b", "a && b", "(a - b) >= 0", "v = 1"]
VARS = ["var_condition_bit", "condition_bit", "sp_condition_bit2", "temp_condition_bit", "other"]


def variants(rng):
    var = rng.choice(VARS[:4])
    expr = rng.choice(EXPRS)
    decl = rng.choice([f"  s32 {var};\n", f"  u8 {var};\n", f"  float {var};\n", f"  int {var};\n", "", f"  s32 {var}, z;\n"])
    lines = []
    n_assign = rng.choice([1, 1, 1, 2])
    shape = [f"  {var} = {expr};" if rng.random() < .93 else f"  {var} = {rng.choice(EXPRS)};" for _ in range(n_assign)]
    mids = ["  x = 1;", "  a += 2;", "  var_fs0 = 3.0f;", "  y++;", "  foo(&a);", "  lbl:", "  lbl: ", "  g(1);", f"  {var} = {expr}; /* c */", "  z = &b;", "  b = a;"]
    seq = []
    for s in shape:
        seq.append(s)
        for _ in range(rng.randint(0, 2)):
            seq.append(rng.choice(mids))
    for _ in range(rng.randint(0, 2)):
        seq.append(rng.choice([f"  if ({var}) {{ z = 1; }}", f"  if (!{var}) {{ z = 2; }}", f"  if ( ! {var} ) z = 3;", f"  if ({var} == 1) z = 3;", f"  w = {var};", f"  if ({var})\n    z = 4;"]))
        seq.append(rng.choice(mids))
    if rng.random() < .15:
        seq.insert(0, f"  if ({var}) z = 9;")
    lines = decl + "\n".join(seq) + "\n"
    ret = f"  lbl2: ;\n" if rng.random() < .1 else ""
    src = f"void {NAME}(s32 a, s32 b)\n{{\n{lines}{ret}}}\n"
    if rng.random() < .1:
        src = src.replace("\n  ", "\n\t")
    return [src, NAME]


FUNCTIONS = {"condition_bit_inline.variants": variants}
