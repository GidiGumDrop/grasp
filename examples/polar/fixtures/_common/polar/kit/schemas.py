from pydantic import UUID4, BaseModel


class Schema(BaseModel): ...


class IDSchema(Schema):
    id: UUID4
