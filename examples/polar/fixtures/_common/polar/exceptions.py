class PolarError(Exception):
    def __init__(self, message: str, status_code: int = 500) -> None: ...

    @classmethod
    def schema(cls): ...


class ResourceNotFound(PolarError):
    def __init__(self, message: str = "Not found", status_code: int = 404) -> None:
        super().__init__(message, status_code)


class PolarRequestValidationError(PolarError):
    def __init__(self, errors) -> None:
        super().__init__("invalid", 422)
