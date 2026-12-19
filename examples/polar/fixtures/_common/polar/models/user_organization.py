from uuid import UUID

from sqlalchemy.orm import Mapped

from polar.kit.db.models.base import Model


class UserOrganization(Model):
    user_id: Mapped[UUID]
    organization_id: Mapped[UUID]
