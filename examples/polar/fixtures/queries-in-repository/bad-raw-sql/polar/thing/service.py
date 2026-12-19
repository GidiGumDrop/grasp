from sqlalchemy import text


async def f(session):
    await session.execute(text("select 1"))
