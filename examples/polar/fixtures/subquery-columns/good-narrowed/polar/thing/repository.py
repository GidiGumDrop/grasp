from sqlalchemy import func, select

from polar.models.thing import Thing


def f():
    return select(Thing).with_only_columns(Thing.id).subquery()
