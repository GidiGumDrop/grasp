def compute_total(items):
    result = 0
    for item in items:
        if item.ok():
            result += round(item.amount())
        else:
            log(item)
    return result
