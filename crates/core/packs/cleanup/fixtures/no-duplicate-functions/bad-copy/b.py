def distinct(xs):
    seen = set()
    out = []
    for x in xs:
        key = str(x).lower()
        if key in seen:
            continue
        seen.add(key)
        out.append(x)
    out.sort()
    return out
