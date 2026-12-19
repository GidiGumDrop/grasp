from uuid import UUID

from sqlalchemy.orm import Mapped, relationship

from polar.kit.db.models.base import RecordModel


class Owner(RecordModel):
    __tablename__ = "owners"
    id: Mapped[UUID]


class Thing(RecordModel):
    __tablename__ = "things"
    id: Mapped[UUID]
    flag: Mapped[bool]
    owner_id: Mapped[UUID]
    owner: Mapped[Owner] = relationship(Owner, lazy="raise")
