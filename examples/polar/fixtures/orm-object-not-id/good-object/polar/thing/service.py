from polar.models.thing import Owner, Thing


def f(owner: Owner):
    return Thing(owner=owner)
