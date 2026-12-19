from polar.kit.repository.base import RepositoryBase
from polar.postgres import AsyncReadSession, AsyncSession


class ThingRepository(RepositoryBase[int]): ...


async def f(session: AsyncReadSession, x):
    repository = ThingRepository.from_session(session)
    await repository.create(x)
