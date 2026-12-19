from sqlalchemy import select

from polar.models.thing import Thing


def f():
    statement = select(Thing)
    return statement.subquery()
