from sqlalchemy import select


async def all(session):
    return await session.execute(select(1))
