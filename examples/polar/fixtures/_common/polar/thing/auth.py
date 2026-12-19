from typing import Annotated

from fastapi import Depends

from polar.auth.dependencies import Authenticator

_ThingRead = Authenticator({"user"})
ThingRead = Annotated[object, Depends(_ThingRead)]
