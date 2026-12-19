from polar.models.thing import Owner, Thing


def f(owner_id: int):
    return Thing(owner_id=owner_id)
