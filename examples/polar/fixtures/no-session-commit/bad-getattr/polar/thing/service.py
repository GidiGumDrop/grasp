from polar.postgres import AsyncSession


async def f(session: AsyncSession):
    await getattr(session, "commit")()
