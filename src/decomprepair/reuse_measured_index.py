"""Reuse a dead scalar local for the byte index after a measured argument.

A MIPS O1 rendering call first calls a width helper, then uses a record byte
to index a coordinate table. Reusing a scalar whose next later use is a definite reset reduced a linked
diagnostic by 20 per site. The local feeds the original coordinate index;
the next use of that local is still its original reset.
"""
import re

from .csource import _blank
from .integer_repair_support import IDENT, edit, split_args, view
from .paired_coordinate_address import _byte_record_index, _definitions
from .pattern_repairs import close
from .pointer_pair_repairs import pure, qualified_types

FAMILY = 'reuse_measured_index'


def _dead_after(text, end, part_end, variable, macros):
    later = text[end:part_end]
    if re.search(rf'&\s*\(*\s*{re.escape(variable)}\b', text):
        return False
    for params, body in macros.values():
        if re.search(rf'\b{re.escape(variable)}\b', body or '') and variable not in [p.strip() for p in (params or '').split(',')]:
            return False
    first = re.search(rf'\b{re.escape(variable)}\b', later)
    if not first:
        return True
    pos = end + first.start()
    if not re.search(r'\{\s*$', text[end:pos]):
        return False
    assign = re.match(rf'{re.escape(variable)}\s*=\s*([^;]+);', text[pos:part_end])
    if not assign or re.search(rf'\b{re.escape(variable)}\b', assign[1]):
        return False
    opening = text.rfind('{', end, pos)
    closing = close(text, opening, '{', '}')
    return bool(closing and not re.search(r'\b(?:case|default)\s*[^;{}]*:', text[pos:closing])
                and not re.search(rf'\b{re.escape(variable)}\b', text[closing:part_end]))



def _inside_loop(text, opening, position):
    # A value dead later in this iteration may be read on the next back edge.
    loops = re.compile(r"\b(?:for|while)\s*\(|\bdo\s*\{")
    for loop in loops.finditer(text, opening, position):
        if loop[0].lstrip().startswith('do'):
            start = text.find('{', loop.start(), loop.end())
            end = close(text, start, '{', '}')
        else:
            paren = text.find('(', loop.start(), loop.end())
            after = close(text, paren, '(', ')')
            if not after:
                return True
            body = re.search(r'\S', text[after:])
            if not body:
                continue
            start = after + body.start()
            if text[start] == '{':
                end = close(text, start, '{', '}')
            else:
                semi = text.find(';', start)
                end = semi + 1 if semi >= 0 else None
        if end and start <= position < end:
            return True
    return False


def variants(source, name, header='', flags=None):
    flags = flags.split() if isinstance(flags, str) else list(flags or ())
    if '-mgp32' not in flags or any(x.startswith(('-D', '-include', '-imacros', '-Wp,', '-Xpreprocessor', '@', '-mgp64'))
                                    or (x.startswith('-mabi') and x not in ('-mabi=32', '-mabi=o32')) for x in flags):
        return []
    clean = _blank(source)
    context = clean + '\n' + _blank(header)
    if (re.search(r'(?m)^\s*#\s*(?:include|if|ifdef|ifndef|elif|else|endif|undef)\b|\b(?:volatile|_Atomic|asm|__asm__|goto|setjmp|longjmp)\b', clean)
            or re.search(r'(?m)^\s*#\s*(?:include|import)\b', _blank(header))
            or 's32' in qualified_types(context)):
        return []
    part = view(source, name)
    if not part:
        return []
    active = clean[clean.rfind('}', 0, part.opening) + 1:part.end]
    macros = _definitions(context)
    if 's32' in macros:
        return []
    names = []
    for decl in re.finditer(r'\bs32\s+(' + IDENT + r')\s*;', clean[part.opening + 1:part.end]):
        before = clean[part.opening + 1:part.opening + 1 + decl.start()]
        if before.count('{') != before.count('}'):
            continue
        n = decl[1]
        shadows = re.findall(rf'\b{IDENT}\s+\**\s*{re.escape(n)}\s*(?=[;=,\[)])', active)
        if len(shadows) == 1:
            names.append(n)
    pattern = re.compile(rf'(?P<draw>{IDENT})\s*\(\s*(?P<first>{IDENT})\s*,\s*(?P<measure>{IDENT})\s*\((?P<margs>[^(){{}};]+)\)\s*,\s*(?P<table>{IDENT})\s*\[\s*(?P<index>{IDENT}\s*\.\s*{IDENT})\s*\]\s*\[\s*1\s*\]')
    result = []
    for m in pattern.finditer(clean, part.opening, part.end):
        if _inside_loop(clean, part.opening, m.start()):
            continue
        if m['draw'] in macros or m['measure'] in macros or m['table'] in macros:
            continue
        opening = clean.find('(', m.start('draw'))
        finish = close(clean, opening, '(', ')')
        semi = re.match(r'\s*;', clean[finish:part.end]) if finish else None
        if not semi or not re.search(rf'\bs32\s+{re.escape(m["measure"])}\s*\([^;{{}}]*\)\s*;', context):
            continue
        end = finish + semi.end()
        if not _byte_record_index(m['index'], clean, _blank(header), macros, active):
            continue
        if not all(pure(m['margs'][a:b], macros) for a, b in split_args(m['margs'])):
            continue
        rest = clean[m.end():finish - 1].lstrip(' ,')
        if not all(pure(rest[a:b], macros) for a, b in split_args(rest)):
            continue
        target = next((n for n in names if n not in macros and n not in re.findall(IDENT, clean[m.start():end])
                       and _dead_after(clean, end, part.end, n, macros)), None)
        if not target:
            continue
        index = source[m.start('index'):m.end('index')]
        code = f'({target} = {index}, {target})'
        result.append((FAMILY, edit(source, [(m.start('index'), m.end('index'), code)])))
    return result[:6]


REPAIR = {'families': (FAMILY,), 'variants': variants, 'needs': ('source', 'name', 'header', 'flags'),
          'archs': ('mips',)}
