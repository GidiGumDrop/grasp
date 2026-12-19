from sqlalchemy import select

from polar.models.thing import Thing


def f():
    return select(Thing).where(Thing.flag.is_(False))
