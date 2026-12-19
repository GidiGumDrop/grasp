import sqlalchemy as sa


async def all(session):
    return await session.execute(sa.select(1))
