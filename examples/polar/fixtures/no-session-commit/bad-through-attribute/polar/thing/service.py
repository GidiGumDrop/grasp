from polar.postgres import AsyncSession

from .repository import ThingRepository


async def create(session: AsyncSession):
    repository = ThingRepository.from_session(session)
    await repository.session.commit()
