from sqlalchemy import ForeignKey, String
from sqlalchemy.orm import Mapped, mapped_column, relationship

from polar.kit.db.models.base import RecordModel
from polar.kit.encryption import EncryptedString
from polar.models.thing import Owner


class Gadget(RecordModel):
    __tablename__ = "x"
    token_hash: Mapped[str] = mapped_column(String)
