from polar.models.thing import Thing


def f():
    return Thing.__table__.c.id.default
