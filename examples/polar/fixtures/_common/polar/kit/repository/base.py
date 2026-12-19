from typing import Self

from polar.kit.db.postgres import AsyncSession


class RepositoryBase[M]:
    def __init__(self, session: AsyncSession) -> None:
        self.session = session

    @classmethod
    def from_session(cls, session: AsyncSession) -> Self: ...

    async def create(self, obj: M) -> M: ...
