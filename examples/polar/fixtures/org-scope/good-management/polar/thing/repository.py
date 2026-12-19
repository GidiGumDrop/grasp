from sqlalchemy import select

from polar.auth.models import AuthSubject
from polar.authz.repository import select_accessible_org_ids
from polar.models.user_organization import UserOrganization


def f(user_id: int):
    return select(UserOrganization).where(UserOrganization.user_id == user_id)
