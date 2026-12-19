from polar.postgres import AsyncSession


async def create(session: AsyncSession):
    await session.flush()
