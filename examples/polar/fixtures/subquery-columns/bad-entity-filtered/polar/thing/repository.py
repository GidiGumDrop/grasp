from sqlalchemy import func, select

from polar.models.thing import Thing


def f():
    return select(Thing).where(Thing.flag).subquery()
