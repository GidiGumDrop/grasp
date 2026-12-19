from sqlalchemy import ForeignKey, String
from sqlalchemy.orm import Mapped, mapped_column, relationship

from polar.kit.db.models.base import RecordModel
from polar.kit.encryption import EncryptedString
from polar.models.thing import Owner


class Payment(RecordModel):
    __tablename__ = "x"
    owner_id: Mapped[int] = mapped_column(ForeignKey("owners.id", ondelete="restrict"))
