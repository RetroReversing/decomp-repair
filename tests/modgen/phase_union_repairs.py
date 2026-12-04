"""Generators for phase_union_repairs: a pointer phase followed by a scalar phase (`variants`), an integer index reused as an array
address for later calls (`array_variants`), and an already merged `__repair_phase_storage` union to separate (`split_variants`), with
flag sets, headers and mutations (escapes, extra uses, narrow types, macros, initializers) so each family fires and declines."""
from modgen.common import mutate

HEADER = 'typedef unsigned char u8; typedef unsigned int u32; typedef int s32; typedef float f32; typedef struct Sound Sound;'
UNION = 'void f(void) { Sound *sound; u8 gear; sound=base; use(sound); gear=input; if(gear>2) gear=2; volume(gear); }'
UNION2 = 'void f(void) { int *p = base; s32 n; use(p); n = input; volume(n); }'
ARRAY = '''struct Point { int x, y, z; };
void observe(volatile int *);
void consume(int *, int *);
void f(struct Point *points, int input)
{
    int first;
    int second;
    int temporary;
    int output[3];
    volatile int decision;
    first = input;
    second = input + 1;
    observe(&decision);
    temporary = first;
    if (decision < 0) {
        first = second;
        second = temporary;
    }
    output[0] = points[first].x;
    output[1] = points[first].y;
    output[2] = points[first].z;
    consume(output, output);
    consume(output, output);
}
'''
SPLIT = """
int f(int *input, int gate) {
    union { int *pointer; int value; } __repair_phase_storage;
    __repair_phase_storage.pointer = input;
    consume(__repair_phase_storage.pointer);
    __repair_phase_storage.value = 12;
    if (gate) {
        __repair_phase_storage.value = 8;
    }
    return __repair_phase_storage.value;
}
"""
MUT = [("volume(gear);", "volume(gear); use(sound);"), ("sound=base;", ""), ("volume(gear);", "volume(gear); escape(&gear);"), ("u8 gear", "unsigned short gear"), ("u8 gear", "s32 gear"),
       ("gear=input;", "gear=input; gear++;"), ("use(sound);", "use(&sound);"), ("use(sound);", "use(sound); sound = 0;"), ("gear>2", "gear>2 && sound"), ("{ Sound", "{ volatile int v; Sound"),
       ("consume(&(__repair_phase_storage.pointer));", ""), ("consume(__repair_phase_storage.pointer);", "consume(&(__repair_phase_storage.pointer));"),
       ("return __repair_phase_storage.value;", "return *__repair_phase_storage.pointer;"), ("__repair_phase_storage.value = 12;", ""),
       ("observe(&decision);", "observe(&decision);\n    consume(&first, &first);"), ("observe(&decision);", "observe(&decision);\n    consume(&(first), &(first));"),
       ("    first = input;\n", ""), ("int output[3];", "int output[3]; int output2[3];"), ("consume(output, output);", "consume(output, output);\n    use(first);"),
       ("int first;", "unsigned first;"), ("int first;", "int *first;"), ("volatile int decision;", "int decision;"), ("second = input + 1;", "second = input + first;"),
       ("temporary = first;", "temporary = first; first = 3;"), ("int temporary;", "int temporary; s32 spare;"), ("sound=base;", "sound=base; sound=sound;"),
       ("Sound *sound;", "Sound *sound, *other;"), ("int *p = base;", "int *p = p;"), ("s32 n;", "u8 n;"), ("use(p);", "use(p); p++;"), ("gate", "gate && 1"), ("int *pointer;", "short *pointer;")]
HEADERS = [HEADER] * 6 + ["", "#define hidden sound", "#define sound other", HEADER.replace("unsigned char u8", "unsigned short u8"), HEADER + "\n#define consume(p) retain_address(&(p))\n",
                          "#define value 1", "#define pointer 2", HEADER + "\n#define use(x) x"]
FLAGSETS = [["-mgp32", "-O2", "-g3"]] * 14 + [["-O2", "-g3"], ["-mgp32", "-mgp64"], ["-m32"], [], ["-mabi=n32", "-mabi=32"], ["-mabi=32"]]
ARCHES = ["mips"] * 14 + ["ppc", "x86", "arm", "thumb", None, "z80"]


def make(seeds, split=False):
    def args(rng):
        src = mutate(rng, rng.choice(seeds), MUT, rounds=(0, 0, 0, 1, 1, 2))
        if rng.random() < .03:
            src = src.replace("}", "", 1)
        name = "f" if rng.random() < .97 else "g"
        a = [src, name, rng.choice(ARCHES), rng.choice(FLAGSETS), rng.choice(HEADERS)]
        return [a[0], a[1], a[2], a[4]] if split else a
    return args


FUNCTIONS = {"phase_union_repairs.variants": make([UNION, UNION, UNION2, SPLIT, ARRAY]),
             "phase_union_repairs.array_variants": make([ARRAY]),
             "phase_union_repairs.split_variants": make([SPLIT], split=True)}
